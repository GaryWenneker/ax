//! GitHub API via octocrab.

use async_trait::async_trait;
use octocrab::Octocrab;

use crate::provider::{DraftPrRequest, PrProvider, PrRef, ReviewComment};

pub struct GithubProvider {
    client: Octocrab,
    owner: String,
    repo: String,
}

impl GithubProvider {
    pub fn new(token: String, owner: String, repo: String) -> Result<Self, octocrab::Error> {
        let client = Octocrab::builder().personal_token(token).build()?;
        Ok(Self {
            client,
            owner,
            repo,
        })
    }

    /// Like [`GithubProvider::new`], against another API root (a local server
    /// in tests).
    #[cfg(test)]
    pub(crate) fn with_base_uri(
        token: String,
        owner: String,
        repo: String,
        base_uri: &str,
    ) -> Result<Self, octocrab::Error> {
        let client = Octocrab::builder()
            .personal_token(token)
            .base_uri(base_uri)?
            .build()?;
        Ok(Self {
            client,
            owner,
            repo,
        })
    }
}

#[async_trait]
impl PrProvider for GithubProvider {
    async fn create_draft_pr(&self, req: DraftPrRequest) -> Result<PrRef, String> {
        let title = req.title;
        let head = req.head_branch;
        let base = req.base_branch;
        let body = req.body;
        let pulls = self.client.pulls(&self.owner, &self.repo);
        let mut op = pulls.create(title.as_str(), head.as_str(), base.as_str());
        op = op.body(body);
        if req.draft {
            op = op.draft(true);
        }
        let pr = op.send().await.map_err(|e| e.to_string())?;
        Ok(PrRef {
            number: pr.number,
            url: pr.html_url.map(|u| u.to_string()).unwrap_or_default(),
            provider: "github".into(),
        })
    }

    async fn request_reviewers(&self, pr: &PrRef, reviewers: &[String]) -> Result<(), String> {
        // `post` (unlike `_post`) turns 4xx/5xx replies into errors.
        let _: serde_json::Value = self
            .client
            .post(
                format!(
                    "/repos/{}/{}/pulls/{}/requested_reviewers",
                    self.owner, self.repo, pr.number
                ),
                Some(&serde_json::json!({ "reviewers": reviewers })),
            )
            .await
            .map_err(describe)?;
        Ok(())
    }

    async fn list_comments(&self, pr: &PrRef) -> Result<Vec<ReviewComment>, String> {
        // The conversation lives on the issue; inline review comments (with a
        // file and line) are a separate endpoint. Both are paginated.
        let conversation = self
            .all_pages(&format!(
                "/repos/{}/{}/issues/{}/comments",
                self.owner, self.repo, pr.number
            ))
            .await?;
        let review = self
            .all_pages(&format!(
                "/repos/{}/{}/pulls/{}/comments",
                self.owner, self.repo, pr.number
            ))
            .await?;
        Ok(conversation
            .iter()
            .chain(review.iter())
            .map(|c| ReviewComment {
                id: c.get("id").map(|v| v.to_string()).unwrap_or_default(),
                author: c
                    .get("user")
                    .and_then(|u| u.get("login"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .into(),
                body: c.get("body").and_then(|v| v.as_str()).unwrap_or("").into(),
                path: c.get("path").and_then(|v| v.as_str()).map(String::from),
                // An outdated inline comment sends `"line": null` and keeps
                // the position in `original_line`, so skip a null `line`.
                line: c
                    .get("line")
                    .and_then(serde_json::Value::as_u64)
                    .or_else(|| c.get("original_line").and_then(serde_json::Value::as_u64))
                    .and_then(|n| u32::try_from(n).ok()),
            })
            .collect())
    }
}

/// Items per page asked from GitHub (its maximum).
const PER_PAGE: usize = 100;
/// Stop after this many pages so a misbehaving server cannot loop forever.
const MAX_PAGES: u32 = 50;

impl GithubProvider {
    /// Every item of a paginated list route, as raw JSON objects.
    async fn all_pages(&self, route: &str) -> Result<Vec<serde_json::Value>, String> {
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
            let items: Vec<serde_json::Value> = self
                .client
                .get(
                    route,
                    Some(&serde_json::json!({ "per_page": PER_PAGE, "page": page })),
                )
                .await
                .map_err(describe)?;
            let full = items.len() >= PER_PAGE;
            out.extend(items);
            if !full {
                break;
            }
        }
        Ok(out)
    }
}

/// An octocrab error with GitHub's own status and message, which the plain
/// `Display` ("GitHub") leaves out.
fn describe(error: octocrab::Error) -> String {
    match error {
        octocrab::Error::GitHub { source, .. } => {
            format!("GitHub {}: {}", source.status_code, source.message)
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_http::{serve, Reply};

    fn pr_ref() -> PrRef {
        PrRef {
            number: 7,
            url: String::new(),
            provider: "github".into(),
        }
    }

    fn provider(base: &str) -> GithubProvider {
        GithubProvider::with_base_uri("token".into(), "o".into(), "r".into(), base).unwrap()
    }

    #[tokio::test]
    async fn request_reviewers_reports_a_rejected_request() {
        let server = serve(|_, _| {
            Some(Reply::json(
                422,
                r#"{"message":"Reviews may only be requested from collaborators.","documentation_url":"https://docs.github.com"}"#,
            ))
        })
        .await;
        let error = provider(&server.base)
            .request_reviewers(&pr_ref(), &["stranger".into()])
            .await
            .unwrap_err();
        assert!(error.contains("collaborators"), "{error}");
        let seen = server.requests.lock().unwrap().clone();
        assert_eq!(seen[0].method, "POST");
        assert_eq!(seen[0].target, "/repos/o/r/pulls/7/requested_reviewers");
    }

    #[tokio::test]
    async fn request_reviewers_accepts_a_success_reply() {
        let server = serve(|_, _| Some(Reply::json(201, r#"{"number":7}"#))).await;
        provider(&server.base)
            .request_reviewers(&pr_ref(), &["kim".into()])
            .await
            .unwrap();
    }

    /// The `page` query parameter (1 when absent).
    fn query_page(target: &str) -> u32 {
        target
            .split_once('?')
            .map(|(_, query)| query)
            .unwrap_or("")
            .split('&')
            .find_map(|pair| pair.strip_prefix("page="))
            .and_then(|value| value.parse().ok())
            .unwrap_or(1)
    }

    fn issue_comment(id: usize) -> String {
        format!(r#"{{"id":{id},"user":{{"login":"kim"}},"body":"note {id}"}}"#)
    }

    #[tokio::test]
    async fn list_comments_pages_through_conversation_and_review_comments() {
        let server = serve(|request, _| {
            let target = request.target.as_str();
            let page = query_page(target);
            if target.starts_with("/repos/o/r/issues/7/comments") {
                let items: Vec<String> = match page {
                    1 => (1..=100).map(issue_comment).collect(),
                    2 => vec![issue_comment(101)],
                    _ => Vec::new(),
                };
                return Some(Reply::json(200, format!("[{}]", items.join(","))));
            }
            if target.starts_with("/repos/o/r/pulls/7/comments") {
                let body = if page == 1 {
                    r#"[{"id":900,"user":{"login":"lee"},"body":"inline","path":"src/a.rs","line":12},{"id":901,"user":{"login":"lee"},"body":"outdated","path":"src/b.rs","line":null,"original_line":12}]"#
                } else {
                    "[]"
                };
                return Some(Reply::json(200, body));
            }
            Some(Reply::json(404, r#"{"message":"Not Found"}"#))
        })
        .await;
        let comments = provider(&server.base)
            .list_comments(&pr_ref())
            .await
            .unwrap();
        assert_eq!(comments.len(), 103, "{}", comments.len());
        let inline = comments
            .iter()
            .find(|c| c.id == "900")
            .expect("review comment");
        assert_eq!(inline.author, "lee");
        assert_eq!(inline.path.as_deref(), Some("src/a.rs"));
        assert_eq!(inline.line, Some(12));
        let outdated = comments
            .iter()
            .find(|c| c.id == "901")
            .expect("outdated review comment");
        assert_eq!(
            outdated.line,
            Some(12),
            "an outdated comment sends line: null and keeps original_line"
        );
        assert!(comments.iter().any(|c| c.id == "101"));
    }

    #[tokio::test]
    async fn list_comments_reports_an_http_error() {
        let server = serve(|_, _| Some(Reply::json(401, r#"{"message":"Bad credentials"}"#))).await;
        let error = provider(&server.base)
            .list_comments(&pr_ref())
            .await
            .unwrap_err();
        assert!(error.contains("Bad credentials"), "{error}");
    }
}
