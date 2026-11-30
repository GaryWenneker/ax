//! Azure DevOps REST API PR integration.

use async_trait::async_trait;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Upper bound for one Azure DevOps request, so a stalled connection cannot
/// hang the ship pipeline.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

use crate::provider::{DraftPrRequest, PrProvider, PrRef, ReviewComment};

pub struct AzureDevOpsProvider {
    client: reqwest::Client,
    org: String,
    project: String,
    repo_id: String,
    auth_header: String,
    /// `https://dev.azure.com`, or a local server in tests.
    api_root: String,
}

impl AzureDevOpsProvider {
    pub fn new(pat: String, org: String, project: String, repo_id: String) -> Self {
        Self::with_api_root(
            pat,
            org,
            project,
            repo_id,
            "https://dev.azure.com".into(),
            REQUEST_TIMEOUT,
        )
    }

    pub(crate) fn with_api_root(
        pat: String,
        org: String,
        project: String,
        repo_id: String,
        api_root: String,
        timeout: Duration,
    ) -> Self {
        use base64::Engine;
        let token = base64::engine::general_purpose::STANDARD.encode(format!(":{pat}"));
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .connect_timeout(timeout.min(Duration::from_secs(10)))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            org,
            project,
            repo_id,
            auth_header: format!("Basic {token}"),
            api_root,
        }
    }

    fn base_url(&self) -> String {
        format!(
            "{}/{}/{}/_apis/git/repositories/{}",
            self.api_root, self.org, self.project, self.repo_id
        )
    }
}

#[derive(Serialize)]
struct AdoPrCreate {
    #[serde(rename = "sourceRefName")]
    source_ref_name: String,
    #[serde(rename = "targetRefName")]
    target_ref_name: String,
    title: String,
    description: String,
    #[serde(rename = "isDraft")]
    is_draft: bool,
}

#[derive(Deserialize)]
struct AdoPrResponse {
    #[serde(rename = "pullRequestId")]
    pull_request_id: u64,
    #[serde(rename = "_links", default)]
    links: Option<serde_json::Value>,
    #[serde(default)]
    repository: Option<serde_json::Value>,
}

/// At most this many characters of an error reply go into the error text.
const ERROR_BODY_CHARS: usize = 300;

/// `"{what}: {status}: {reason}"`, with the reason taken from the reply body.
async fn http_error(what: &str, resp: reqwest::Response) -> String {
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    let reason = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(String::from))
        .unwrap_or(text);
    let reason = ax_utils::truncate_chars(reason.trim(), ERROR_BODY_CHARS, "...");
    if reason.is_empty() {
        format!("{what}: {status}")
    } else {
        format!("{what}: {status}: {reason}")
    }
}

impl AzureDevOpsProvider {
    /// The page a person opens for pull request `id` (the API's `url` field
    /// is the REST resource, not a web page).
    fn web_url(&self, pr: &AdoPrResponse) -> String {
        let id = pr.pull_request_id;
        if let Some(href) = pr
            .links
            .as_ref()
            .and_then(|l| l.pointer("/web/href"))
            .and_then(|v| v.as_str())
        {
            return href.to_string();
        }
        if let Some(repo_web) = pr
            .repository
            .as_ref()
            .and_then(|r| r.get("webUrl"))
            .and_then(|v| v.as_str())
        {
            return format!("{}/pullrequest/{id}", repo_web.trim_end_matches('/'));
        }
        format!(
            "{}/{}/{}/_git/{}/pullrequest/{id}",
            self.api_root, self.org, self.project, self.repo_id
        )
    }
}

#[async_trait]
impl PrProvider for AzureDevOpsProvider {
    async fn create_draft_pr(&self, req: DraftPrRequest) -> Result<PrRef, String> {
        let url = format!("{}/pullrequests?api-version=7.1", self.base_url());
        let body = AdoPrCreate {
            source_ref_name: format!("refs/heads/{}", req.head_branch),
            target_ref_name: format!("refs/heads/{}", req.base_branch),
            title: req.title,
            description: req.body,
            is_draft: req.draft,
        };
        let resp = self
            .client
            .post(&url)
            .header(AUTHORIZATION, &self.auth_header)
            .header(CONTENT_TYPE, "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(http_error("AzDO create PR", resp).await);
        }
        let pr: AdoPrResponse = resp.json().await.map_err(|e| e.to_string())?;
        Ok(PrRef {
            number: pr.pull_request_id,
            url: self.web_url(&pr),
            provider: "azure_devops".into(),
        })
    }

    async fn request_reviewers(&self, pr: &PrRef, reviewers: &[String]) -> Result<(), String> {
        // One reviewer per call: PUT .../pullrequests/{id}/reviewers/{reviewerId}.
        for reviewer in reviewers {
            let mut url = reqwest::Url::parse(&format!(
                "{}/pullrequests/{}/reviewers",
                self.base_url(),
                pr.number
            ))
            .map_err(|e| e.to_string())?;
            url.path_segments_mut()
                .map_err(|_| "AzDO base URL cannot take a path".to_string())?
                .push(reviewer);
            url.set_query(Some("api-version=7.1"));
            let resp = self
                .client
                .put(url)
                .header(AUTHORIZATION, &self.auth_header)
                .header(CONTENT_TYPE, "application/json")
                .json(&serde_json::json!({ "vote": 0 }))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(http_error(&format!("AzDO add reviewer {reviewer}"), resp).await);
            }
        }
        Ok(())
    }

    async fn list_comments(&self, pr: &PrRef) -> Result<Vec<ReviewComment>, String> {
        let url = format!(
            "{}/pullrequests/{}/threads?api-version=7.1",
            self.base_url(),
            pr.number
        );
        let resp = self
            .client
            .get(&url)
            .header(AUTHORIZATION, &self.auth_header)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(http_error("AzDO list comments", resp).await);
        }
        let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        if let Some(threads) = body.get("value").and_then(|v| v.as_array()) {
            for thread in threads {
                if let Some(comments) = thread.get("comments").and_then(|c| c.as_array()) {
                    for c in comments {
                        let system =
                            c.get("commentType").and_then(|v| v.as_str()) == Some("system");
                        let deleted = c.get("isDeleted").and_then(|v| v.as_bool()) == Some(true);
                        if system || deleted {
                            continue;
                        }
                        out.push(ReviewComment {
                            id: c
                                .get("id")
                                .and_then(|v| v.as_i64())
                                .map(|n| n.to_string())
                                .unwrap_or_default(),
                            author: c
                                .get("author")
                                .and_then(|a| a.get("displayName"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .into(),
                            body: c
                                .get("content")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .into(),
                            path: thread
                                .get("threadContext")
                                .and_then(|tc| tc.get("filePath"))
                                .and_then(|v| v.as_str())
                                .map(String::from),
                            line: thread
                                .get("threadContext")
                                .and_then(|tc| tc.get("rightFileStart"))
                                .and_then(|r| r.get("line"))
                                .and_then(|v| v.as_u64())
                                .map(|n| n as u32),
                        });
                    }
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_http::{serve, Reply};

    fn provider(base: &str, timeout: Duration) -> AzureDevOpsProvider {
        AzureDevOpsProvider::with_api_root(
            "pat".into(),
            "org".into(),
            "proj".into(),
            "repo-id".into(),
            base.into(),
            timeout,
        )
    }

    fn pr_ref() -> PrRef {
        PrRef {
            number: 7,
            url: String::new(),
            provider: "azure_devops".into(),
        }
    }

    fn draft() -> DraftPrRequest {
        DraftPrRequest {
            title: "t".into(),
            body: "b".into(),
            head_branch: "feature".into(),
            base_branch: "main".into(),
            draft: true,
        }
    }

    #[tokio::test]
    async fn create_draft_pr_returns_the_web_page_not_the_rest_url() {
        let server = serve(|_, base| {
            Some(Reply::json(
                201,
                format!(
                    r#"{{"pullRequestId":7,"url":"{base}/org/proj/_apis/git/repositories/repo-id/pullRequests/7","repository":{{"webUrl":"{base}/org/proj/_git/repo"}}}}"#
                ),
            ))
        })
        .await;
        let pr = provider(&server.base, Duration::from_secs(5))
            .create_draft_pr(draft())
            .await
            .unwrap();
        assert_eq!(pr.number, 7);
        assert_eq!(
            pr.url,
            format!("{}/org/proj/_git/repo/pullrequest/7", server.base)
        );
        assert!(!pr.url.contains("_apis"), "{}", pr.url);
    }

    #[tokio::test]
    async fn create_draft_pr_falls_back_to_a_built_web_url() {
        let server = serve(|_, _| {
            Some(Reply::json(
                201,
                r#"{"pullRequestId":9,"url":"https://dev.azure.com/org/proj/_apis/git/repositories/repo-id/pullRequests/9"}"#,
            ))
        })
        .await;
        let pr = provider(&server.base, Duration::from_secs(5))
            .create_draft_pr(draft())
            .await
            .unwrap();
        assert_eq!(
            pr.url,
            format!("{}/org/proj/_git/repo-id/pullrequest/9", server.base)
        );
    }

    #[tokio::test]
    async fn create_draft_pr_error_names_the_reason_from_the_body() {
        let server = serve(|_, _| {
            Some(Reply::json(
                409,
                r#"{"message":"TF401179: An active pull request for the source and target branch already exists."}"#,
            ))
        })
        .await;
        let error = provider(&server.base, Duration::from_secs(5))
            .create_draft_pr(draft())
            .await
            .unwrap_err();
        assert!(error.contains("409"), "{error}");
        assert!(error.contains("TF401179"), "{error}");
    }

    #[tokio::test]
    async fn a_stalled_server_times_out_instead_of_hanging() {
        let server = serve(|_, _| None).await;
        let result = tokio::time::timeout(
            Duration::from_secs(10),
            provider(&server.base, Duration::from_millis(300)).create_draft_pr(draft()),
        )
        .await;
        let inner = result.expect("the provider must give up on its own");
        assert!(inner.is_err());
    }

    #[tokio::test]
    async fn request_reviewers_puts_each_reviewer_on_its_own_route() {
        let server = serve(|_, _| Some(Reply::json(200, r#"{"vote":0}"#))).await;
        provider(&server.base, Duration::from_secs(5))
            .request_reviewers(&pr_ref(), &["a-guid".into(), "b guid".into()])
            .await
            .unwrap();
        let seen = server.requests.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].method, "PUT");
        assert_eq!(
            seen[0].target,
            "/org/proj/_apis/git/repositories/repo-id/pullrequests/7/reviewers/a-guid?api-version=7.1"
        );
        assert_eq!(
            seen[1].target,
            "/org/proj/_apis/git/repositories/repo-id/pullrequests/7/reviewers/b%20guid?api-version=7.1"
        );
        let body: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
        assert_eq!(body, serde_json::json!({ "vote": 0 }));
    }

    #[tokio::test]
    async fn request_reviewers_reports_a_rejected_reviewer() {
        let server =
            serve(|_, _| Some(Reply::json(400, r#"{"message":"Invalid reviewer"}"#))).await;
        let error = provider(&server.base, Duration::from_secs(5))
            .request_reviewers(&pr_ref(), &["nobody".into()])
            .await
            .unwrap_err();
        assert!(error.contains("400"), "{error}");
        assert!(error.contains("Invalid reviewer"), "{error}");
    }

    #[tokio::test]
    async fn list_comments_reports_an_http_error_instead_of_no_comments() {
        let server = serve(|_, _| Some(Reply::json(401, "{}"))).await;
        let error = provider(&server.base, Duration::from_secs(5))
            .list_comments(&pr_ref())
            .await
            .unwrap_err();
        assert!(error.contains("401"), "{error}");
    }

    #[tokio::test]
    async fn list_comments_skips_system_and_deleted_comments() {
        let server = serve(|_, _| {
            Some(Reply::json(
                200,
                r#"{"value":[{"threadContext":{"filePath":"/src/a.rs","rightFileStart":{"line":4}},"comments":[
                    {"id":1,"author":{"displayName":"Kim"},"content":"fix this","commentType":"text"},
                    {"id":2,"author":{"displayName":"Azure"},"content":"policy","commentType":"system"},
                    {"id":3,"author":{"displayName":"Kim"},"content":"gone","commentType":"text","isDeleted":true}
                ]}]}"#,
            ))
        })
        .await;
        let comments = provider(&server.base, Duration::from_secs(5))
            .list_comments(&pr_ref())
            .await
            .unwrap();
        assert_eq!(comments.len(), 1, "{comments:?}");
        assert_eq!(comments[0].id, "1");
        assert_eq!(comments[0].path.as_deref(), Some("/src/a.rs"));
        assert_eq!(comments[0].line, Some(4));
    }
}
