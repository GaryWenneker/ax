# Plan 03: Universal model gateway

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md)
- Spec scenarios: C1-C7
- Request phase: 03 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [x] Fetch and record current official API documentation per provider in `PROVIDERS.md` (URL, date)
- [x] `IntelligenceProvider` trait: health, models, execute
- [ ] Embeddings call (plan 10, where an external embedding index is first used)
- [x] Adapters: OpenAI, Anthropic, Gemini, OpenAI-compatible, Ollama, Azure OpenAI
- [x] Capability records per model with overrides from configuration
- [x] Error normalization table
- [x] Usage accounting from each response shape
- [ ] Batch execution as bounded concurrent calls

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [x] C1: request and response shape per adapter — evidence: `tests/providers.rs` (12), `tests/transport.rs` (6)
- [x] C2: every error class, no header or body in the message
- [x] C3: discovery plus overrides
- [ ] C3 grep gate for model names in code (final gauntlet)
- [x] C4, C5, C6: capability handling
- [x] C7: redirects refused (real transport against a local listener)
- [x] Each OpenAI-compatible endpoint is documented in `PROVIDERS.md` with what its documentation states; none is a compiled-in preset, each is a user-configured `openai-compatible` provider with per-model records. Original wording: each OpenAI-compatible preset (LM Studio, OpenRouter, DeepSeek, Mistral, xAI, Groq, Together) has its own capability record with a documentation source or `unknown`

## Deferred, with reason

- Amazon Bedrock and Google Vertex AI (D9)
- Streaming (D10)
- Provider batch APIs with deferred results

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | Six dialects, transport and the HTTP provider done. OpenAI uses Chat Completions (see PROVIDERS.md). No real provider was called |
