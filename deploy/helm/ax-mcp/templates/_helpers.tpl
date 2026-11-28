{{- define "ax-mcp.fullname" -}}
{{- if contains .Chart.Name .Release.Name -}}{{ .Release.Name | trunc 63 | trimSuffix "-" }}{{- else -}}{{ printf "%s-%s" .Release.Name .Chart.Name | trunc 63 | trimSuffix "-" }}{{- end -}}
{{- end -}}

{{- define "ax-mcp.selectorLabels" -}}
app.kubernetes.io/name: {{ .Chart.Name }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "ax-mcp.labels" -}}
{{ include "ax-mcp.selectorLabels" . }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version }}
{{- end -}}

{{- define "ax-mcp.secretName" -}}
{{- default (include "ax-mcp.fullname" .) .Values.ax.existingSecret -}}
{{- end -}}

{{- define "ax-mcp.image" -}}
{{- printf "%s:%s" .Values.image.repository (default (printf "%s-server" .Chart.AppVersion) .Values.image.tag) -}}
{{- end -}}
