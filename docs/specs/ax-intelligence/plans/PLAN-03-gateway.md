# Plan 03: Universal model gateway

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md)
- Spec scenarios: C1-C7
- Request phase: 03 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Fetch and record current official API documentation per provider in `PROVIDERS.md` (URL, date)
- [ ] `IntelligenceProvider` trait: health, models, execute, embed
- [ ] Adapters: OpenAI, Anthropic, Gemini, OpenAI-compatible, Ollama, Azure OpenAI
- [ ] Capability records per model with overrides from configuration
- [ ] Error normalization table
- [ ] Usage accounting from each response shape
- [ ] Batch execution as bounded concurrent calls

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] C1: request and response shape per adapter against the recording server
- [ ] C2: every error class, no header or body in the message
- [ ] C3: discovery plus overrides; no model name in routing code (grep gate with negative control)
- [ ] C4, C5, C6: capability handling
- [ ] C7: redirects refused
- [ ] Each OpenAI-compatible preset (LM Studio, OpenRouter, DeepSeek, Mistral, xAI, Groq, Together) has its own capability record with a documentation source or `unknown`

## Deferred, with reason

- Amazon Bedrock and Google Vertex AI (D9)
- Streaming (D10)
- Provider batch APIs with deferred results

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
