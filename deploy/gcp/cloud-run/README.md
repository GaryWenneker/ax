# ax remote MCP server on Google Cloud Run (gcloud)

Deployment centre: <https://getax.wenneker.io/deploy/>

[`service.yaml`](service.yaml) is the Cloud Run service of
[`../../terraform/gcp-cloud-run/`](../../terraform/gcp-cloud-run/) as Knative YAML. Use one
of the two, not both. These commands create what the YAML refers to and then the service.
They have been checked against the gcloud reference, not run on a project.

```bash
PROJECT=my-project REGION=europe-west4
PROJECT_NUMBER="$(gcloud projects describe "$PROJECT" --format='value(projectNumber)')"
gcloud config set project "$PROJECT"
gcloud services enable run.googleapis.com artifactregistry.googleapis.com secretmanager.googleapis.com

# Cloud Run cannot pull from ghcr.io; a remote repository proxies it.
gcloud artifacts repositories create ghcr --location="$REGION" --repository-format=docker \
  --mode=remote-repository --remote-repo-config-desc="GitHub Container Registry" \
  --remote-docker-repo=https://ghcr.io

# Secrets (version 1 each; service.yaml pins key '1').
openssl rand -hex 32 | tr -d '\n' | gcloud secrets create ax-mcp-api-key --data-file=-
printf '%s' 'https://github.com/OWNER/REPO' | gcloud secrets create ax-mcp-repo-url --data-file=-

# The identity the container runs as: it may read the two secrets and nothing else.
gcloud iam service-accounts create ax-mcp-run --display-name="ax remote MCP server (Cloud Run)"
for s in ax-mcp-api-key ax-mcp-repo-url; do
  gcloud secrets add-iam-policy-binding "$s" --role=roles/secretmanager.secretAccessor \
    --member="serviceAccount:ax-mcp-run@$PROJECT.iam.gserviceaccount.com"
done

sed -e "s/<PROJECT_NUMBER>/$PROJECT_NUMBER/g" -e "s/<PROJECT>/$PROJECT/g" -e "s/<REGION>/$REGION/g" \
  service.yaml > /tmp/ax-mcp-service.yaml
gcloud run services replace /tmp/ax-mcp-service.yaml --region "$REGION"

# ax checks the bearer key itself; MCP clients cannot also send a Cloud Run IAM token.
gcloud run services add-iam-policy-binding ax-mcp --region "$REGION" \
  --member=allUsers --role=roles/run.invoker

gcloud run services describe ax-mcp --region "$REGION" --format='value(status.url)'
```

Agents connect to `https://ax-mcp-<PROJECT_NUMBER>.<REGION>.run.app/projects/project/mcp`
with `Authorization: Bearer <the key in ax-mcp-api-key>`. If the URL that `describe` prints
differs from `AX_PUBLIC_URL` in the YAML, change the YAML and run `replace` again.

Limitations: no volume (the checkout and the index are rebuilt at every start, memories
written by clients are lost on restart), one instance billed while idle, the remote
repository pull-through is not tested. See the Terraform module's README for details.
