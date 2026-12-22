{{- /*
Helpers for the ax-mcp Helm chart (ax headless remote MCP server).
https://getax.wenneker.io/deploy/
*/ -}}

{{- define "ax-mcp.fullname" -}}
{{- if contains .Chart.Name .Release.Name -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name .Chart.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}

{{- define "ax-mcp.selectorLabels" -}}
app.kubernetes.io/name: ax-mcp
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "ax-mcp.labels" -}}
{{ include "ax-mcp.selectorLabels" . }}
app.kubernetes.io/part-of: ax
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" }}
{{- end -}}

{{- /* Fails the render when a required setting is missing or unsafe. */ -}}
{{- define "ax-mcp.validate" -}}
{{- if not .Values.existingSecret -}}
{{- fail "existingSecret is required: create a Secret with AX_REPO_URL and AX_API_KEY and name it here" -}}
{{- end -}}
{{- if not (hasPrefix "https://" (.Values.publicUrl | default "")) -}}
{{- fail (printf "publicUrl must be an https:// origin (got %q)" (.Values.publicUrl | default "")) -}}
{{- end -}}
{{- if hasPrefix "latest" .Values.image.tag -}}
{{- fail "image.tag must be a published ax release such as 2026.13.14-server, never latest" -}}
{{- end -}}
{{- end -}}
