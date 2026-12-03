# Provider API sources

Read from each provider's official documentation on 2026-11-29. The adapters in `crates/ax-intelligence/src/provider/dialect.rs` are written against what these pages state. Most pages were read through a summarising fetcher, so field names are as documented and example JSON is not verbatim. An item marked "not confirmed" is not relied on by the code.

No model name, price or limit is compiled into ax. A model's capabilities come from the provider's listing, where the listing states them, and from the user's `models` overrides in configuration. Anything else is unknown, and unknown is never read as supported or as free.

## What the adapters use

| Provider (config `type`) | Request | Auth header | Structured output | Usage fields read | Listing |
|---|---|---|---|---|---|
| OpenAI (`openai`) | `POST https://api.openai.com/v1/chat/completions`, `max_completion_tokens`, system and user messages | `Authorization: Bearer` | `response_format.json_schema` when the model's record says so, else `json_object` when it says JSON mode, else none | `usage.prompt_tokens`, `completion_tokens`, `completion_tokens_details.reasoning_tokens` | `GET /v1/models`, `data[].id` |
| OpenAI-compatible (`openai-compatible`) | `POST {endpoint}/chat/completions`, `max_tokens` | `Authorization: Bearer` | Same rule; nothing is assumed from OpenAI | same | `GET {endpoint}/models` |
| Azure OpenAI (`azure-openai`) | `POST {endpoint}/openai/v1/chat/completions`, `model` is the deployment | `api-key` | as OpenAI | as OpenAI | `GET {endpoint}/openai/v1/models` |
| Anthropic (`anthropic`) | `POST https://api.anthropic.com/v1/messages`, top-level `system`, `max_tokens`, header `anthropic-version: 2026-10-21` | `x-api-key` | `output_config.format` with `type: json_schema` | `usage.input_tokens` + `cache_read_input_tokens` + `cache_creation_input_tokens`, `output_tokens`, `output_tokens_details.thinking_tokens` | `GET /v1/models?limit=1000`: `data[].id`, `max_input_tokens`, `max_tokens`, `capabilities.structured_outputs.supported` |
| Google Gemini (`gemini`) | `POST https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent`, `systemInstruction`, `generationConfig.maxOutputTokens` | `x-goog-api-key` (never the `?key=` query form) | `generationConfig.responseMimeType: application/json` with `responseJsonSchema` | `usageMetadata.promptTokenCount`, `candidatesTokenCount`, `thoughtsTokenCount` | `GET /v1beta/models?pageSize=1000`: `models[].name`, `inputTokenLimit`, `outputTokenLimit`, `supportedGenerationMethods` |
| Ollama (`ollama`) | `POST http://127.0.0.1:11434/api/chat`, `stream: false`, `options.num_predict` | none locally | `format`: the schema, or `"json"` | `prompt_eval_count`, `eval_count` | `GET /api/tags`: `models[].name` |

## Decisions the documentation forced

- **Anthropic and `temperature`.** API version `2026-10-21` rejects `temperature` on every model. The adapter never sends it to Anthropic.
- **OpenAI: Chat Completions, not Responses.** OpenAI recommends the Responses API for new projects and keeps Chat Completions supported. The adapter uses Chat Completions because the same code then serves OpenAI, Azure and every compatible endpoint. A Responses adapter is a later addition, not a correction.
- **Azure.** The v1 data plane (`/openai/v1/...`, no dated `api-version`) is the current one. The dated deployment path is not implemented.
- **Gemini.** The guides now lead with the Interactions API; `generateContent` remains in the reference and is what the adapter uses. Two forms of structured output are documented for it; the adapter uses `responseMimeType` with `responseJsonSchema` from the reference.
- **Retry.** `retry-after` (seconds) and `retry-after-ms` are read on a 429. A date-form `retry-after` is not read.

## Compatible endpoints

Each is configured as `openai-compatible` with its base URL. Whether a model accepts `response_format: json_schema` is set per model in the user's `models` overrides; the table says what the provider's documentation states.

| Provider | Base URL | `json_schema` in `response_format` |
|---|---|---|
| OpenRouter | `https://openrouter.ai/api/v1` | Yes, per underlying endpoint |
| DeepSeek | `https://api.deepseek.com` | No: `text` or `json_object` only |
| Mistral | `https://api.mistral.ai/v1` | Yes, most current models |
| xAI | `https://api.x.ai/v1` | Not confirmed for chat completions |
| Groq | `https://api.groq.com/openai/v1` | Yes, on a limited model list |
| Together AI | `https://api.together.ai/v1` | Yes, on supported models |
| LM Studio | `http://localhost:1234/v1` | Yes, model-dependent |

## Not confirmed, and therefore not relied on

- OpenAI: the full error body; the status for an unknown model (ax maps any 404 to `model_not_found`).
- Gemini: the exact error body nesting; whether an invalid key is 400 or 403 (ax reports 400 as `request_rejected` and 403 as `permission_denied`); any retry header; schema-less JSON mode (the adapter sets only `responseMimeType` for it).
- Ollama cloud: status codes for an invalid key; any retry header.
- Azure: whether the error object is wrapped in `error`; per-status codes; the retry header name.
- xAI: `response_format` on chat completions.
- DeepSeek: the auth header was not on the pages read (`Authorization: Bearer` is assumed, as for every compatible endpoint).

ax reads no error body into an error message, so the unconfirmed error shapes do not affect what it reports.

## Sources

- OpenAI: https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create · https://developers.openai.com/api/reference/overview · https://developers.openai.com/api/reference/resources/models/methods/list · https://developers.openai.com/api/docs/guides/error-codes · https://developers.openai.com/api/docs/guides/rate-limits · https://developers.openai.com/api/docs/guides/migrate-to-responses
- Anthropic: https://platform.claude.com/docs/en/api/overview · https://platform.claude.com/docs/en/api/versioning · https://platform.claude.com/docs/en/api/messages · https://platform.claude.com/docs/en/build-with-claude/structured-outputs · https://platform.claude.com/docs/en/build-with-claude/handling-stop-reasons · https://platform.claude.com/docs/en/api/models/list · https://platform.claude.com/docs/en/api/errors · https://platform.claude.com/docs/en/api/rate-limits
- Google Gemini: https://aistudio.google.com/api-reference/generate-content/generate-content.md · https://aistudio.google.com/api-reference/models/list-models.md · https://aistudio.google.com/docs/api-errors.md?generate-content=true
- Ollama: https://docs.ollama.com/api/introduction · https://docs.ollama.com/api/chat · https://docs.ollama.com/api/errors · https://raw.githubusercontent.com/ollama/ollama/main/docs/api.md
- Azure OpenAI: https://learn.microsoft.com/en-us/azure/ai-foundry/openai/api-version-lifecycle · https://learn.microsoft.com/en-us/azure/ai-foundry/openai/latest · https://learn.microsoft.com/en-us/azure/ai-foundry/openai/how-to/structured-outputs
- Compatible endpoints: https://openrouter.ai/docs/features/structured-outputs · https://api-docs.deepseek.com/api/create-chat-completion · https://docs.mistral.ai/capabilities/structured_output/custom · https://docs.x.ai/docs/guides/structured-outputs · https://console.groq.com/docs/structured-outputs · https://docs.together.ai/docs/json-mode · https://lmstudio.ai/docs/developer/openai-compat/structured-output
