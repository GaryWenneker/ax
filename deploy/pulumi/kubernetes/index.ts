// Pulumi program that installs the ax headless remote MCP server (ax-mcp) on an existing
// Kubernetes cluster: a namespace, the Secret "ax-mcp" built from Pulumi secret config
// (repoUrl, apiKey) and the Helm chart in deploy/helm/ax-mcp (one replica, ReadWriteOnce
// volume, ClusterIP Service, NetworkPolicy). The kubeconfig comes from the environment or the
// kubernetes:kubeconfig config. Deployment Center: https://getax.wenneker.io/deploy/
import * as path from "path";
import * as pulumi from "@pulumi/pulumi";
import * as k8s from "@pulumi/kubernetes";

const config = new pulumi.Config();

// Secrets: set with `pulumi config set --secret`.
const repoUrl = config.requireSecret("repoUrl");
const apiKey = config.requireSecret("apiKey");

const publicUrl = config.require("publicUrl");
if (!/^https:\/\/[A-Za-z0-9.-]+(:[0-9]+)?$/.test(publicUrl)) {
  throw new Error(`publicUrl must be an https:// origin without path (got "${publicUrl}")`);
}

const namespaceName = config.get("namespace") ?? "ax";
const apiKeyWrite = config.getBoolean("apiKeyWrite") ?? false;
const projectId = config.get("projectId") ?? "project";
const repoRef = config.get("repoRef") ?? "";
const storageClass = config.get("storageClass") ?? "";
const valuesFile = config.get("valuesFile");

const chartDir = path.join(__dirname, "..", "..", "helm", "ax-mcp");

const namespace = new k8s.core.v1.Namespace("ax", {
  metadata: {
    name: namespaceName,
    labels: { "app.kubernetes.io/part-of": "ax" },
  },
});

const secret = new k8s.core.v1.Secret(
  "ax-mcp",
  {
    metadata: {
      name: "ax-mcp",
      namespace: namespace.metadata.name,
      labels: {
        "app.kubernetes.io/name": "ax-mcp",
        "app.kubernetes.io/part-of": "ax",
      },
    },
    type: "Opaque",
    stringData: {
      AX_REPO_URL: repoUrl,
      AX_API_KEY: apiKey,
    },
  },
  { additionalSecretOutputs: ["stringData", "data"] },
);

const chart = new k8s.helm.v4.Chart(
  "ax-mcp",
  {
    chart: chartDir,
    namespace: namespace.metadata.name,
    valueYamlFiles: valuesFile
      ? [new pulumi.asset.FileAsset(path.resolve(__dirname, valuesFile))]
      : [],
    values: {
      existingSecret: "ax-mcp",
      publicUrl,
      apiKeyWrite,
      projectId,
      repoRef,
      persistence: { storageClass },
    },
  },
  { dependsOn: [secret] },
);

export const namespaceOut = namespace.metadata.name;
export const endpoint = `${publicUrl}/projects/${projectId}/mcp`;
export const resources = chart.resources.apply((items) => items.length);
