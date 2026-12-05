#!/usr/bin/env bash
# Runs every validator for the deployment templates (deploy/README.md). A validator that is
# not installed is reported as skipped, unless AX_VALIDATE_REQUIRE_ALL=1 (CI), where a
# missing tool fails the run. Usage: bash deploy/scripts/validate.sh
set -uo pipefail

deploy="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$deploy/.." && pwd)"
cd "$repo" || exit 1
require_all="${AX_VALIDATE_REQUIRE_ALL:-0}"
k8s_version="${AX_KUBERNETES_VERSION:-1.31.0}"
passed=(); failed=(); skipped=()

run() { # name command...
  local name="$1"; shift
  local out
  if out="$("$@" 2>&1)"; then passed+=("$name"); printf 'ok      %s\n' "$name"
  else failed+=("$name"); printf 'FAILED  %s\n%s\n' "$name" "$(printf '%s\n' "$out" | tail -25)"; fi
}
have() { # name tool
  if command -v "$2" >/dev/null 2>&1; then return 0; fi
  if [ "$require_all" = 1 ]; then failed+=("$1 (missing $2)"); printf 'FAILED  %s: %s is not installed\n' "$1" "$2"
  else skipped+=("$1"); printf 'skip    %s (%s not installed)\n' "$1" "$2"; fi
  return 1
}
# kubeconform with the OpenShift schemas of the datree catalogue for the Route.
kubeconform_cmd="kubeconform -strict -summary -kubernetes-version $k8s_version -schema-location default -schema-location 'https://raw.githubusercontent.com/datreeio/CRDs-catalog/main/openshift/v4.15-strict/{{.ResourceKind}}_{{.Group}}_{{.ResourceAPIVersion}}.json'"

# Registry and generated files.
if have registry node; then
  run "registry schema and pins" node deploy/scripts/check-registry.mjs
  run "cloud-init is generated from the units" node deploy/scripts/render-cloud-init.mjs --check
fi

# Shell scripts.
if have shellcheck shellcheck; then
  run "shellcheck" shellcheck -s sh deploy/scripts/install-host.sh deploy/docker/run.sh
  bash_scripts=(deploy/tests/smoke.sh deploy/scripts/validate.sh)
  [ -f deploy/kubernetes/render.sh ] && bash_scripts+=(deploy/kubernetes/render.sh)
  run "shellcheck (bash)" shellcheck "${bash_scripts[@]}"
fi

# Compose.
compose=()
if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then compose=(docker compose)
elif command -v docker-compose >/dev/null 2>&1; then compose=(docker-compose)
elif command -v podman >/dev/null 2>&1; then compose=(podman compose); fi
if [ ${#compose[@]} -gt 0 ]; then
  tmp="$(mktemp -d)"; cp deploy/docker/compose.yaml deploy/docker/Caddyfile "$tmp/"; cp deploy/docker/ax.env.example "$tmp/ax.env"
  run "compose config" sh -c "cd '$tmp' && ${compose[*]} config -q"
  rm -rf "$tmp"
elif [ "$require_all" = 1 ]; then failed+=("compose (missing docker)"); else skipped+=("compose"); fi

# YAML, JSON, TOML, XML.
if have yamllint yamllint; then
  yaml_files=()
  while IFS= read -r f; do yaml_files+=("$f"); done < <(find deploy .do render.yaml -name '*.yml' -o -name '*.yaml' 2>/dev/null | grep -v -e node_modules -e '/templates/' -e '/kubernetes/ax-mcp.yaml' | sort)
  run "yamllint" yamllint -d '{extends: relaxed, rules: {line-length: disable}}' "${yaml_files[@]}"
fi
run "json" sh -c 'find deploy -name "*.json" -not -path "*/node_modules/*" -print0 | xargs -0 -n1 python3 -m json.tool >/dev/null'
[ -f deploy/fly/fly.toml ] && run "fly.toml" python3 -c "import tomllib; tomllib.load(open('deploy/fly/fly.toml','rb'))"
[ -f deploy/nas/unraid/ax-mcp.xml ] && have "unraid xml" xmllint && run "unraid xml" xmllint --noout deploy/nas/unraid/ax-mcp.xml

# Azure.
if [ -d deploy/azure ] && have "bicep" az; then
  for b in deploy/azure/*/main.bicep; do
    out="$(dirname "$b")/azuredeploy.json"
    run "bicep build $(basename "$(dirname "$b")")" bash -c "az bicep build --file '$b' --stdout > /tmp/ax-arm.json && diff -q <(python3 -m json.tool --sort-keys /tmp/ax-arm.json | grep -v templateHash) <(python3 -m json.tool --sort-keys '$out' | grep -v templateHash) >/dev/null"
  done
fi

# AWS.
if [ -d deploy/aws ] && have cfn-lint cfn-lint; then run "cfn-lint" cfn-lint deploy/aws/*/template.yaml; fi

# Terraform and OpenTofu.
for tool in terraform tofu; do
  [ -d deploy/terraform ] || break
  if have "$tool" "$tool"; then
    run "$tool fmt" "$tool" fmt -check -recursive deploy/terraform
    for m in deploy/terraform/*/; do
      run "$tool validate $(basename "$m")" sh -c "cd '$m' && $tool init -backend=false -input=false >/dev/null && $tool validate && rm -rf .terraform"
    done
  fi
done

# Kubernetes.
if [ -d deploy/kustomize ] && have kustomize kustomize && have kubeconform kubeconform; then
  for k in deploy/kustomize/base deploy/kustomize/overlays/enterprise deploy/openshift; do
    [ -f "$k/kustomization.yaml" ] && run "kustomize $k" sh -c "kustomize build '$k' | $kubeconform_cmd -"
  done
  [ -x deploy/kubernetes/render.sh ] && run "kubernetes manifest is generated" deploy/kubernetes/render.sh --check
fi
if [ -d deploy/helm/ax-mcp ] && have helm helm && have kubeconform kubeconform; then
  run "helm lint" helm lint --strict deploy/helm/ax-mcp --set publicUrl=https://ax.example.com
  for v in default deploy/helm/values/*.yaml; do
    args=(--set publicUrl=https://ax.example.com); [ "$v" = default ] || args+=(-f "$v")
    run "helm template $(basename "$v")" sh -c "helm template ax-mcp deploy/helm/ax-mcp ${args[*]} | kubeconform -strict -summary -kubernetes-version $k8s_version -"
  done
fi
if [ -f deploy/nomad/ax-mcp.nomad.hcl ] && have nomad nomad; then
  run "nomad fmt" nomad fmt -check deploy/nomad/ax-mcp.nomad.hcl
  run "nomad job validate" nomad job validate -var public_url=https://ax.example.com deploy/nomad/ax-mcp.nomad.hcl
fi

# Ansible.
if [ -f deploy/ansible/playbook.yml ]; then
  have ansible-playbook ansible-playbook && run "ansible syntax" ansible-playbook --syntax-check -i localhost, deploy/ansible/playbook.yml
  have ansible-lint ansible-lint && run "ansible-lint" ansible-lint deploy/ansible/playbook.yml
fi

printf '\n%d passed, %d failed, %d skipped\n' "${#passed[@]}" "${#failed[@]}" "${#skipped[@]}"
[ ${#skipped[@]} -gt 0 ] && printf 'skipped: %s\n' "${skipped[*]}"
[ ${#failed[@]} -eq 0 ]
