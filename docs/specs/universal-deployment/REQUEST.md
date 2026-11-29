# Request (verbatim)

The owner's assignment of 2026-11-28, kept verbatim as the source of the specification.

````text
AX Universal Deployment & Distribution

1. Objective

Your responsibility is to design, implement, validate, maintain and publish a complete universal deployment and distribution system for AX (Agent Xpansion).

AX must be easily deployable across local infrastructure, virtual machines, container platforms, enterprise environments and major cloud providers.

All supported deployment methods must be accessible through the official AX website.

Repositories and environments:

- Repository: https://github.com/GaryWenneker/ax
- Website: https://getax.wenneker.io/
- Container registry: GitHub Container Registry
- Website deployment: Netlify

You are responsible for delivering working implementations, not merely recommendations or example configurations.

2. Analyse the existing implementation

Before making changes:

- Inspect the existing repository, container images, release pipelines, documentation and website.
- Retrieve relevant specifications, plans, rules and architectural decisions from AX.
- Identify existing deployment configurations and reuse them where possible.
- Determine the actual runtime requirements, configuration parameters, ports, storage requirements and supported architectures.
- Inspect authentication, discovery, replication, administration and networking requirements.
- Determine which existing container image variants are appropriate for each deployment platform.
- Verify all image names and tags against the actual container registry.
- Do not use fictional configuration parameters, image tags or endpoints.

Create and store a master specification in AX, together with implementation plans and individually verifiable acceptance criteria.

The specification is the source of truth.

3. Supported deployment platforms

Implement and maintain deployment templates for the following platforms.

Local and self-hosted

- [ ] Docker
- [ ] Docker Compose
- [ ] Podman
- [ ] Podman Compose
- [ ] Podman Quadlet / systemd
- [ ] Portainer
- [ ] Linux bare metal
- [ ] Linux virtual machines
- [ ] Proxmox virtual machines
- [ ] Synology NAS
- [ ] QNAP NAS
- [ ] Unraid
- [ ] TrueNAS

Microsoft Azure

- [ ] Azure Container Apps
- [ ] Azure Container Instances
- [ ] Azure Kubernetes Service
- [ ] Azure App Service for Containers
- [ ] Azure Virtual Machines

Provide:

- Bicep templates
- ARM JSON templates generated from Bicep where appropriate
- Azure CLI deployment commands
- Parameter files
- Deploy to Azure buttons where officially supported
- Persistent storage configurations
- Private networking configurations
- Managed identity integration where applicable

Amazon Web Services

- [ ] Amazon ECS
- [ ] AWS Fargate
- [ ] Amazon EC2
- [ ] Amazon EKS
- [ ] AWS App Runner, if compatible and available

Provide:

- CloudFormation templates
- AWS CLI deployment commands
- Launch Stack buttons where supported
- IAM configurations
- Persistent storage configurations
- Networking and load balancer configurations

Google Cloud Platform

- [ ] Google Cloud Run
- [ ] Google Compute Engine
- [ ] Google Kubernetes Engine

Provide:

- Deployment YAML
- Google Cloud CLI commands
- Terraform configurations
- Identity and access management configurations
- Persistent storage solutions
- Direct deployment links where officially supported

Additional cloud providers

- [ ] DigitalOcean
- [ ] Hetzner Cloud
- [ ] Oracle Cloud Infrastructure
- [ ] Scaleway
- [ ] OVHcloud
- [ ] Vultr
- [ ] Railway
- [ ] Render
- [ ] Fly.io

Use native deployment mechanisms where available and appropriate.

For every platform, verify actual compatibility with AX before marking it as supported.

Kubernetes and enterprise platforms

- [ ] Kubernetes
- [ ] Helm
- [ ] Kustomize
- [ ] Rancher
- [ ] Red Hat OpenShift
- [ ] K3s
- [ ] MicroK8s
- [ ] Nomad

Provide production-ready manifests, resource configurations, persistent volumes, secrets, networking and health checks.

Infrastructure as Code

- [ ] Terraform
- [ ] OpenTofu
- [ ] Pulumi
- [ ] Ansible
- [ ] Cloud-init

Where possible, create reusable modules instead of duplicating infrastructure definitions.

4. Deployment profiles

Create reusable deployment profiles that can be mapped to compatible providers.

Minimal

- Single AX instance
- Minimal resource requirements
- Suitable for development and evaluation
- Persistent storage when required

Standard

- Production-ready single instance
- Persistent storage
- Authentication
- Automatic restart
- Health monitoring

Server

- Headless deployment
- Remote client connectivity
- Existing configuration support
- Secure remote access
- Optional administration interface

Enterprise

- Private networking
- Strong authentication
- Controlled access
- Backup and recovery
- Monitoring and logging
- Replication where supported

Replica

- Connection to an existing AX server
- Synchronisation configuration
- Secure authentication
- Existing project and configuration support

High Availability

Only provide this profile where the actual AX architecture supports it.

Never assume that multiple container replicas can safely share a database or filesystem.

5. Central deployment registry

Create a single machine-readable deployment registry that acts as the source of truth for all deployment options.

For each provider and deployment method, include:

- Unique identifier
- Provider name
- Display name
- Category
- Provider icon or logo reference
- Description
- Supported deployment profiles
- Supported operating systems and architectures
- Required configuration
- Container image reference
- Deployment template references
- Deployment URL
- Installation commands
- Documentation URL
- CPU and memory requirements
- Persistent storage requirements
- Networking capabilities
- Authentication capabilities
- Known limitations
- Support status
- Validation status
- Last validation date
- Compatible AX versions

Use a documented, versioned JSON schema or equivalent.

The website, documentation and validation workflows must consume this registry.

Do not maintain separate, manually synchronised lists.

6. Repository structure

Introduce a consistent deployment directory structure that integrates with the existing AX repository.

Suggested structure:

deploy/
  registry/
  docker/
  podman/
  portainer/
  azure/
    container-apps/
    container-instances/
    kubernetes/
    app-service/
    virtual-machine/
  aws/
    ecs/
    fargate/
    ec2/
    eks/
  gcp/
    cloud-run/
    compute-engine/
    gke/
  digitalocean/
  hetzner/
  oracle/
  scaleway/
  ovh/
  vultr/
  railway/
  render/
  fly/
  kubernetes/
  helm/
  kustomize/
  openshift/
  nomad/
  terraform/
  opentofu/
  pulumi/
  ansible/
  cloud-init/
  nas/
  scripts/
  tests/
  docs/

Adapt this structure where necessary to avoid conflicts with existing implementation conventions.

7. Interactive website deployment centre

Create a dedicated deployment centre on the official AX website.

Suggested URL:

"https://getax.wenneker.io/deploy/"

Integrate it into the existing navigation and design system.

The deployment centre must be generated from the central deployment registry.

Categories

- Local installation
- Containers
- Cloud providers
- Kubernetes
- Virtual machines
- Enterprise
- NAS and home servers
- Infrastructure as Code

Provider cards

Every deployment option must display:

- Provider logo
- Provider and service name
- Short description
- Compatibility status
- Deployment complexity
- Supported profiles
- Minimum resource requirements
- Persistent storage support
- Relevant limitations
- Documentation link
- Deployment action

Deployment configurator

Create an interactive configurator that allows users to select:

- Deployment provider
- Deployment platform
- AX version
- Deployment profile
- CPU architecture
- CPU allocation
- Memory allocation
- Storage allocation
- Hostname
- Network configuration
- Authentication method
- Administration interface
- Replica configuration
- Automatic updates, where supported

Only present settings that are valid for the selected platform and AX version.

Generate the corresponding configuration, template and installation commands dynamically.

Available actions

Depending on the platform, provide:

- Deploy now
- Deploy to Azure
- Launch AWS Stack
- Open Cloud Console
- Copy installation command
- Download configuration
- Download deployment template
- Download deployment package
- View documentation
- View source on GitHub

Use official provider deployment mechanisms.

Never simulate a one-click deployment when the provider does not support one.

Cloud deployment must take place in the user's own cloud account. The AX website must not collect or store cloud credentials.

8. Website design requirements

Follow the existing AX visual identity.

- Monochrome dark design
- Professional, technical appearance
- Compact provider cards
- Recognisable official provider logos
- Responsive desktop and mobile layouts
- Search and filtering
- Clear compatibility indicators
- Accessible controls
- Minimal visual clutter
- No unnecessary animations
- No horizontal scrolling on mobile
- Consistent typography and spacing

Do not redesign unrelated sections of the website.

9. Compatibility and security

AX is not necessarily a stateless HTTP application.

Every platform must be validated against actual AX requirements, including:

- TCP connectivity
- UDP connectivity
- UDP discovery
- MCP remote connectivity
- Persistent databases
- Filesystem locking
- Database consistency
- Replication
- Authentication
- Passkeys
- Token management
- TLS
- Reverse proxies
- Multiple network ports
- Graceful shutdown
- Offline operation
- Existing configuration reuse
- Backup and recovery

Do not assume that cloud platforms support UDP discovery, local persistent storage or arbitrary network protocols.

Where native discovery is unavailable, use an existing supported explicit endpoint configuration if available.

Do not place SQLite or another embedded database on a network filesystem unless its safety and compatibility have been established.

Do not introduce a mandatory cloud dependency into AX.

Use secure defaults:

- Least-privilege permissions
- Non-root containers where possible
- No hardcoded credentials
- No publicly exposed administration endpoints by default
- No anonymous remote access by default
- Secret management through the selected infrastructure
- Restricted networking
- Versioned container images
- Explicit user confirmation before creating billable infrastructure

10. Compatibility status

Every deployment option must receive one of the following statuses:

- Verified: Successfully deployed and tested end to end.
- Validated: Configuration and templates validated, but no complete infrastructure deployment performed.
- Experimental: Implementation exists but has known limitations or incomplete validation.
- Unsupported: Platform cannot currently meet the required AX runtime conditions.

Do not display unverified platforms as fully supported.

Include a clear explanation for every limitation.

11. Automated validation

Implement automated validation for all deployment templates.

Include, where applicable:

- Docker build validation
- Multi-architecture image validation
- Docker Compose validation
- Podman validation
- Bicep compilation
- ARM template validation
- CloudFormation linting
- Terraform validation
- OpenTofu validation
- Helm linting
- Kubernetes schema validation
- Security scanning
- Container startup tests
- Health checks
- Authentication tests
- Persistent storage tests
- Configuration tests
- Restart and recovery tests
- Replication tests
- Website build validation
- Deployment link validation
- Browser-based end-to-end testing

Use temporary environments for infrastructure testing.

Never create paid cloud resources without explicit authorisation.

Automatically clean up temporary infrastructure.

A successful syntax check is not equivalent to a successful deployment.

12. Release integration

Integrate deployment templates into the existing AX release pipeline.

Whenever a new AX release becomes available:

1. Verify published container images and architectures.
2. Update the deployment registry.
3. Validate deployment templates.
4. Check for configuration changes.
5. Update compatibility information.
6. Regenerate installation commands.
7. Regenerate documentation.
8. Build the website.
9. Execute website tests.
10. Publish the updated deployment centre.

Support pinned versions and the latest stable release.

Do not blindly replace existing image tags with "latest".

Existing installations must remain compatible with their selected versions.

13. Continuous maintenance

Create automated workflows that periodically check:

- Cloud provider API changes
- Deprecated deployment mechanisms
- Infrastructure template changes
- Container image availability
- Broken deployment URLs
- Dependency vulnerabilities
- Unsupported provider configurations
- Documentation inconsistencies
- New AX releases
- New supported deployment platforms

Automatically resolve safe, non-breaking issues.

Create a clearly documented issue or pull request for changes requiring architectural decisions.

Generate a deployment health report containing the current status of every platform.

14. Netlify publication

Inspect the existing website deployment process.

Reuse the existing Netlify project and configuration.

After implementation:

- Build the website.
- Execute all relevant tests.
- Validate the deployment centre in a preview environment.
- Check responsive desktop and mobile behaviour.
- Verify download URLs and deployment actions.
- Commit changes with descriptive commit messages.
- Push changes through the existing authorised workflow.
- Publish to Netlify.
- Verify the production website.

Do not modify unrelated Netlify settings, DNS configurations or existing production infrastructure.

Never report a successful publication without verifying the result.

15. Execution protocol

Operate autonomously within the authorised scope.

- Do not stop after creating a specification or implementation plan.
- Continue directly with implementation.
- Complete all independent tasks without requesting unnecessary confirmation.
- Use AX to maintain specifications, plans, execution history and architectural decisions.
- Update acceptance criteria as work progresses.
- Only mark tasks complete when supported by validation evidence.
- Resolve implementation and test failures before continuing.
- Use separate phases and incremental commits.
- Preserve existing functionality.
- Do not introduce unnecessary architectural changes.
- Do not delete existing deployment configurations without migration paths.
- Do not perform destructive or billable operations without authorisation.
- If a specific task is blocked, document the blocker and continue with independent tasks.

16. Definition of done

This assignment is complete when:

- [ ] All listed deployment platforms have been investigated.
- [ ] All technically compatible deployment methods have working templates.
- [ ] Unsupported platforms are explicitly documented.
- [ ] A central deployment registry exists.
- [ ] A website deployment centre is implemented.
- [ ] Users can configure and download deployment packages.
- [ ] Native one-click deployments are available where supported.
- [ ] Deployment templates are versioned.
- [ ] Automated validation is integrated into CI/CD.
- [ ] Deployment compatibility is accurately displayed.
- [ ] Release integration is operational.
- [ ] Continuous maintenance workflows are operational.
- [ ] Security requirements are satisfied.
- [ ] The website is successfully published to Netlify.
- [ ] The production website has been verified.
- [ ] AX specifications and implementation plans reflect the delivered functionality.

Start by analysing the existing implementation and creating the master specification in AX. Immediately proceed with implementation and continue until all achievable acceptance criteria have been satisfied.

The final deliverable must be a working, maintainable deployment ecosystem, not a proposal.
````
