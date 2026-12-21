<!-- ax on Amazon Web Services: CloudFormation templates for ECS on Fargate and EC2. Deployment Center: https://getax.wenneker.io/deploy/ -->
# ax on AWS

CloudFormation templates for the ax remote MCP server. Both run exactly one instance of
`ghcr.io/garywenneker/ax-slim:2026.13.12-server` (parameter `AxVersion`) in your own account.
Deployment Center: <https://getax.wenneker.io/deploy/>.

| Template | What it creates | State |
|---|---|---|
| [`ecs-fargate/template.yaml`](ecs-fargate/template.yaml) | ECS cluster, one Fargate task, internet-facing ALB (HTTPS 443 with your ACM certificate, HTTP 80 redirects), log group (30 days), least-privilege roles | none: rebuilt at every start |
| [`ec2/template.yaml`](ec2/template.yaml) | Ubuntu 24.04 instance (default `t4g.small`), encrypted 20 GiB gp3 root volume, Elastic IP, security group 80/443, Session Manager role | kept on the EBS volume |

Both create billable resources (an ALB and Fargate task, or an instance, a volume and an
Elastic IP). Validate with `cfn-lint deploy/aws/*/template.yaml`.

## ECS on Fargate

You need a VPC with two public subnets in different Availability Zones, an ACM certificate
for your domain in the stack's region, and two plain-text secrets in Secrets Manager. The
repository URL is a secret too, because it can contain a token.

```bash
aws secretsmanager create-secret --name ax-mcp/repo-url \
  --secret-string 'https://github.com/OWNER/REPO'
aws secretsmanager create-secret --name ax-mcp/api-key \
  --secret-string "$(openssl rand -hex 32)"
```

Each command prints the secret's `ARN`. Then:

```bash
aws cloudformation deploy \
  --template-file deploy/aws/ecs-fargate/template.yaml \
  --stack-name ax-mcp \
  --capabilities CAPABILITY_IAM \
  --parameter-overrides \
    VpcId=vpc-0123456789abcdef0 \
    SubnetIds=subnet-aaaaaaaaaaaaaaaaa,subnet-bbbbbbbbbbbbbbbbb \
    CertificateArn=arn:aws:acm:eu-west-1:123456789012:certificate/... \
    DomainName=ax.example.com \
    RepoUrlSecretArn=arn:aws:secretsmanager:eu-west-1:123456789012:secret:ax-mcp/repo-url-... \
    ApiKeySecretArn=arn:aws:secretsmanager:eu-west-1:123456789012:secret:ax-mcp/api-key-...

aws cloudformation describe-stacks --stack-name ax-mcp \
  --query 'Stacks[0].Outputs' --output table
```

Point `DomainName` at the `LoadBalancerDnsName` output (CNAME, or a Route 53 alias). Agents
connect to the `McpUrl` output with `Authorization: Bearer <api key>`.

Optional parameters: `ApiKeyWrite=1` (the key may write memories and policy), `ProjectId`
(default `project`), `CpuArchitecture=X86_64` (default `ARM64`), `AssignPublicIp=DISABLED`
(only in private subnets with a NAT gateway; the task must reach `ghcr.io`).

Notes:

- The task execution role may only read the two secret ARNs and write its log group; the task
  role has no permissions. If a secret is encrypted with your own KMS key instead of
  `aws/secretsmanager`, also allow `kms:Decrypt` on that key for the execution role.
- One task, never two: the deployment stops the old task before it starts the new one
  (`MinimumHealthyPercent 0`, `MaximumPercent 100`), so an update has a short outage.
- The first start clones and indexes the repository; ax opens port 8080 only after that. The
  health check grace period is 15 minutes.
- No persistent storage. The only volume Fargate offers for persistence is EFS (NFS), and
  SQLite WAL is not safe on a network filesystem. The checkout and the index are rebuilt at
  every start, and memories written by clients are lost on restart. Use EC2 or EKS (Helm
  chart with an EBS gp3 volume) when state must survive.
- To rotate the key, update the secret and force a new deployment:
  `aws ecs update-service --cluster <cluster> --service <service> --force-new-deployment`.

## EC2

You need a public subnet. The instance has no key pair and port 22 is closed; open a shell
with Session Manager (the `SessionManagerCommand` output).

```bash
aws cloudformation deploy \
  --template-file deploy/aws/ec2/template.yaml \
  --stack-name ax-mcp \
  --capabilities CAPABILITY_IAM \
  --parameter-overrides \
    VpcId=vpc-0123456789abcdef0 \
    SubnetId=subnet-aaaaaaaaaaaaaaaaa \
    DomainName=ax.example.com \
    RepoUrl='https://github.com/OWNER/REPO' \
    ApiKey="$(openssl rand -hex 32)"
```

Keep the key you generated: the stack does not show it again (`NoEcho`). Point `DomainName`
at the `PublicIp` output (A record). The user data writes `/etc/ax-mcp/ax.env` (mode 600) and
runs [`install-host.sh`](../scripts/install-host.sh), which installs Podman, the Quadlet units
and Caddy; Caddy gets a certificate once DNS points at the instance.

Optional parameters: `ApiKeyWrite=1`, `InstanceType` (default `t4g.small`) together with
`Architecture` (`arm64` default, `amd64` for `t3`, `m7i` and other x86 types).

The API key and the repository URL are in the instance user data, which root on the instance
can read through the metadata service (IMDSv2 is required) and IAM users with
`ec2:DescribeInstanceAttribute` can read too. Rotate the key after the first start:

```bash
aws ssm start-session --target <instance id>
sudo sed -i "s/^AX_API_KEY=.*/AX_API_KEY=$(openssl rand -hex 32)/" /etc/ax-mcp/ax.env
sudo grep '^AX_API_KEY=' /etc/ax-mcp/ax.env
sudo systemctl restart ax-mcp
```

## Why there is no Launch Stack button

A Launch Stack link (`console.aws.amazon.com/cloudformation/home#/stacks/create/review?templateURL=...`)
only accepts a `templateURL` on Amazon S3. ax's templates are served from GitHub and
getax.wenneker.io, not from an S3 bucket, so the Deployment Center opens the CloudFormation
console instead: choose **Upload a template file** and select the downloaded `template.yaml`.

## Why there is no App Runner template

AWS App Runner pulls images only from Amazon ECR and ECR Public. The ax image is published on
GitHub Container Registry, so App Runner cannot run it without you mirroring the image into
your own ECR repository. App Runner also has no persistent storage.

## Delete

```bash
aws cloudformation delete-stack --stack-name ax-mcp
```

The secrets are not part of the stack; delete them with `aws secretsmanager delete-secret`
when you no longer need them.
