# P01.E — MeMo research reference verification

| Field | Value |
|---|---|
| Task ID | AX-SPEC-INTELLIGENCE-001 rev 1.0 / P01 / P01.E / round P01-R01 |
| Role | Specification validator / research verifier |
| Date | 2026-12-06 |
| Spec sections checked | §2 (target architecture, MeMo note), §5.4 (learning loop), §6.1 (runtime and hardware), §6.2 (proposed config), P07, P08 |
| AX status | ax MCP tools not present in this agent; `ax` CLI not on PATH. Offline events were **not** written because this task restricts writes to this one file → `AX: UNPERSISTED` for this verifier's notes. The orchestrator should persist the findings. |

## Retrieval method and timestamps (UTC)

| Time | Source | Method | Result |
|---|---|---|---|
| 2026-12-06T09:16:49Z | `https://arxiv.org/abs/2605.15156` | `curl` via agent proxy; parsed `citation_*` meta tags, abstract, submission history, licence link | HTTP 200 |
| 2026-12-06T09:16:49Z | `gh api repos/arunv3rma/MeMo`, `.../contents` | GitHub CLI | **HTTP 403**: GitHub API access to this repository is not enabled for this session (a session policy, not evidence that the repo is missing) |
| 2026-12-06T09:16:59Z | `https://github.com/arunv3rma/MeMo`, `https://api.github.com/repos/arunv3rma/MeMo` | `curl` | HTTP 403 (same session policy) |
| 2026-12-06T09:16:59Z | `raw.githubusercontent.com/arunv3rma/MeMo/HEAD/{README.md,LICENSE}` | `curl` | HTTP 200 (README 10 787 B, LICENSE 1 067 B) |
| 2026-12-06T09:17:06Z | Raw `memo_requirements.txt`, `lfm_requirements.txt`, `.env_sample`, sub-READMEs (`data_processing_utils`, `data_synthesis_pipeline`, `model_merging_scripts`, `evaluation_pipeline`) | `curl` | HTTP 200; `sft_training/README.md` → 404 (no README in that directory) |
| 2026-12-06T09:17:06Z | `https://huggingface.co/api/collections/Glow-AI/memo-memory-as-a-model` + per-item `api/models`, `api/datasets` | `curl` (metadata JSON only; no weights downloaded) | HTTP 200 |
| ~09:17Z | `git ls-remote https://github.com/arunv3rma/MeMo` | git through proxy | `refs/heads/main` = HEAD = `a679d322cf7723185f14603a67595bf0bdf98c69`; other branches `docs/ryanq/updateREADME`, `feat/ryanq/code_for_reproduction` |
| 2026-12-06T09:17:24Z | `https://arxiv.org/html/2605.15156v2` | `curl`, HTML stripped to text for grep | HTTP 200 (full paper text incl. appendices) |
| ~09:17Z | HF metadata of base models `Qwen/Qwen2.5-1.5B-Instruct`, `Qwen/Qwen2.5-14B-Instruct`, `google/gemma-3-1b-it`, `LiquidAI/LFM2.5-1.2B-Instruct` | `curl` HF API | HTTP 200 |

Raw-file reads use the `HEAD` alias. The `git ls-remote` HEAD SHA was taken at the same time, so all repository facts below are tied to commit `a679d322…` with moderate confidence. The raw URLs were not pinned to that SHA.

## Reference verification table

| Reference | Resolved? | Title / identity | Version | Licence | Notes |
|---|---|---|---|---|---|
| arXiv:2605.15156 | **Yes** | *MeMo: Memory as a Model*. Authors: Ryan Wei Heng Quek, Sanghyuk Lee, Alfred Wei Lun Leong, Arun Verma, Alok Prakash, Nancy F. Chen, Bryan Kian Hsiang Low, Daniela Rus, Armando Solar-Lezama (NUS, A*STAR, SMART, U. Tokyo / Liquid AI, MIT CSAIL per HTML affiliations) | v1: Thu 14 May 2026 17:51:34 UTC (490 KB); **v2: Wed 20 May 2026 17:53:38 UTC (495 KB)** (current) | Paper: **CC BY 4.0** (arXiv licence link `creativecommons.org/licenses/by/4.0/`; HTML banner "License: CC BY 4.0") | Subjects cs.CL, cs.AI, cs.LG. The v1→v2 diff was not reviewed. |
| github.com/arunv3rma/MeMo | **Yes (partially)**: GitHub API/web returned 403 under session policy; contents were confirmed through raw.githubusercontent and `git ls-remote` | README title "MeMo: Memory as a Model". It links arXiv 2605.15156, a project blog `arunv3rma.github.io/blogs/memo/` and the HF collection `Glow-AI/memo-memory-as-a-model`. Its BibTeX matches the paper's authors. | No releases/tags checked (API blocked); `main` @ `a679d322cf7723185f14603a67595bf0bdf98c69` | **MIT** (SPDX `MIT`), "Copyright (c) 2026 Arun Verma" | Python 3.10. The repo has two environments: `memo` and `lfm`. The paper and the repo match. |
| HF collection Glow-AI "MeMo: Memory as a Model" | Yes | 1 dataset `Glow-AI/MeMo` and 26 model repos: full-SFT and `Lora_*` checkpoints for Qwen2.5-1.5B/14B, Gemma3-1B, LFM 1.2B/2.5-1.2B, plus one TIES-merged 14B | n/a | **No licence declared** in `cardData` for the dataset or for the sampled models (4 checked) | Treat it as all rights reserved, pending clarification. The fine-tuned checkpoints also inherit base-model terms. |

## Method summary (sourced)

All points below come from the abstract (A), the README (R) or the paper HTML v2 (P, with section or appendix).

- **Core idea (A, R).** New knowledge is encoded into a **dedicated, separately trained Memory model (MEM)**. The LLM (the "Executive model", EM) stays frozen and can be closed-source. MeMo needs no access to the EM's weights or logits. Inference retrieval cost is independent of corpus size.
- **Training data (R, P §4).** A frozen **Generator model** (paper: Qwen2.5-32B-Instruct served via vLLM) converts a corpus into a "reflection QA" dataset through a **5-step pipeline**: fact extraction → consolidation → verification → entity surfacing → cross-document synthesis. Paper Appendix C says Step 5 scales quadratically and is computationally expensive. The merging experiment uses subsets of 640k reflection QA pairs each (P §5.5 / App. H).
- **Training method (P §5, App. F, App. O).** The primary method is **full-parameter SFT**. The MEM is initialised from Qwen2.5-14B-Instruct for the headline results and trained 3 epochs with fused AdamW and DeepSpeed ZeRO-2. **LoRA-based SFT is an ablation only** (App. O): it targets q/k/v/o/gate/up/down projections, rank 8 / alpha 16 for the 1–1.5B models and rank 16 / alpha 32 for 14B, with dropout 0.05. The paper reports that LoRA underperformed full SFT notably for LFM2.5 because of a module-name and architecture mismatch. Its general conclusion is that full SFT was chosen. LoRA is presented as a parameter-efficient alternative.
- **Memory model sizes (R, P App. M/N).** The README says "1.5B–14B". The experiments use Qwen2.5-1.5B-Instruct, Qwen2.5-14B-Instruct, Gemma3-1B-IT and LFM2.5-1.2B-Instruct. **No 3B or 7B memory model is evaluated.**
- **Incremental knowledge (R, P §5.5 / App. H).** New corpora are handled by training a **separate MEM per corpus** and **merging in parameter space**, with Linear, SLERP, Task Vectors, TIES, DARE-Linear or DARE-TIES (optional). The alternative is full retraining on the union. The paper does not describe a scheduled or periodic consolidation loop.
- **Inference protocol (R, P §4.4).** A structured multi-turn, 3-stage protocol: grounding → entity identification → answer synthesis. The **EM** decomposes the query into sub-queries, the MEM answers them, and the EM synthesises the answer. Evaluation runs two vLLM servers, one for the EM and one for the MEM.
- **Evaluation (R, P).** The benchmarks are BrowseComp-Plus (300 questions), NarrativeQA (293) and MuSiQue (1 000). The EM is Qwen2.5-32B-Instruct or Gemini-3-Flash. Answers are scored as **binary accuracy judged by Gemini-2.5-Flash-Lite via DeepEval**. The baselines are BM25, NV-Embed-V2, HippoRAG2, perfect-retrieval oracle and closed-book ICL. *The paper's scores are not reproduced here and must not be used as AX results (SPEC P08 gate).*

## Requirements (as published)

| Aspect | Verified value | Source |
|---|---|---|
| Hardware (paper) | NVIDIA **H100 / H200** GPUs. Example costs: data generation ≈240/200/150 GPU-h (BCP/NQA/MSQ); a 14B MEM SFT run ≈180/150/90 GPU-h; merging experiment reported in 8×H100 GPU-hours | P App. G, H |
| Apple Silicon / MLX / llama.cpp / QLoRA / quantisation | **Not mentioned** anywhere in the paper text or the fetched READMEs | grep over P and R |
| Core deps (`memo_requirements.txt`) | torch 2.8.0, transformers 4.56.2, peft 0.18.1, trl 0.29.0, deepspeed 0.18.8, **flash_attn 2.8.3**, **vllm 0.10.2**, accelerate 1.13.0, datasets 4.8.2, deepeval 3.9.5, openai 2.28.0, wandb 0.25.1 | R |
| LFM deps (`lfm_requirements.txt`) | torch 2.10.0, transformers 5.0.0, vllm 0.18.1, flashinfer-python 0.6.6 (separate env) | R |
| External services | `.env` with `OPENAI_API_KEY` (DeepEval LLM scoring; README), `OPENROUTER_*` (optional routing), `WANDB_API_KEY` (optional). The paper's judge is Gemini-2.5-Flash-Lite and its EM includes Gemini-3-Flash, both of which are **paid remote APIs**. | R, `.env_sample`, P |
| Code licence | MIT | LICENSE @ main |
| Paper licence | CC BY 4.0 | arXiv |
| Released data/checkpoints | Hugging Face `Glow-AI`, **no licence metadata** | HF API |
| Base model licences (HF metadata only) | Qwen2.5-1.5B-Instruct and Qwen2.5-14B-Instruct: `apache-2.0`. Gemma-3-1b-it: `gemma`, gated (manual acceptance). LFM2.5-1.2B-Instruct: `other` / `lfm1.0` (custom; terms not reviewed). The Generator Qwen2.5-32B-Instruct was not checked. | HF API |
| Benchmark dataset licences (BrowseComp-Plus, NarrativeQA, MuSiQue) | **Not verified** in this round | — |

## Assumption vs verified

| SPEC assumption (location) | Verified against reference | Status |
|---|---|---|
| "MeMo-inspired dedicated memory model"; executive model unchanged and vendor-independent (§0, §2) | MeMo uses a separate MEM with a frozen, black-box-compatible EM | **Consistent** |
| MeMo provides the "Semantic" memory channel alongside RAG (§2 table) | MeMo is positioned as an **alternative** to RAG, with no retrieval index. Hybrid MeMo+RAG routing is not evaluated in the paper. | **AX extension** (already labelled so in §2) |
| "Incremental consolidation → verified reflections → versioned dataset" (§2, P06/P07) | The paper has a 5-step reflection pipeline that includes a "consolidation" step inside data synthesis and a "verification" step by the Generator. AX's evidence-linked verification against authoritative records, together with permission and lineage tracking, is not in the paper. | **Partially aligned**; AX adds verification semantics |
| Periodic / weekly consolidation and retraining (§5.4, §6.2 `scheduler.strategy = "weekly"`, P11) | The paper handles new corpora by per-corpus SFT plus parameter merging, or by full retrain. There is no schedule. | **Deviation (AX extension)** |
| LoRA adapter strategy, `method = "lora"` (§6.1, §6.2, P08.D) | The primary method is **full SFT**. LoRA is an ablation that the paper reports as weaker in some settings, with a strong architecture dependence (LFM2.5). | **Deviation**: LoRA results may not reflect paper behaviour |
| Small models 1.5B–7B; 3B for first meaningful prototype (§6.1, P08.C) | Evaluated sizes are 1B, 1.2B, 1.5B and 14B. Headline results use **14B**. 3B and 7B are untested in the paper. | **Deviation / evidence gap** |
| Apple Silicon M4 Pro 48 GB; MLX/MLX-LM, PyTorch/PEFT, llama.cpp (§6.1, P08.B) | The paper uses H100/H200 only. The repo pins flash_attn, DeepSpeed and vLLM, all CUDA-oriented. MLX, Apple and llama.cpp are not mentioned. | **Deviation**: the reference implementation cannot be assumed to run on the target; a port or re-implementation is needed |
| QLoRA / quantised training (P08.D) | Not mentioned | **Unsupported by reference** |
| "Do not begin with a 32B training workload" (§6.1) | The paper's Generator (32B) is an inference workload, not training. It still implies a large serving cost for reflection generation. | **Consistent in letter**; Generator sizing for AX is unaddressed |
| No silent data transfer; external inference disabled by default (§0.1, §6.2) | The repo's eval uses OpenAI or Gemini LLM judges and optional OpenRouter. The paper EM includes Gemini-3-Flash. | **Conflict if the repo's scripts are reused as-is** |
| Model lifecycle / registry / adapters with immutable base revision (§5.3, P08.G, P09) | The paper ships full and LoRA checkpoints without licence or registry metadata | **AX extension** |
| Executive-driven multi-turn protocol | The protocol relies on the EM decomposing queries and running a 3-stage dialogue with the MEM. In AX the executive is an external agent (Claude, Codex, …) reached via MCP/CLI, and the spec's router (§2 / P10) is not specified to run this protocol. | **Unaddressed design gap** |
| Evaluation vs strongest non-MeMo hybrid with same executive (P08.H, P15) | The paper compares with BM25, NV-Embed-V2 and HippoRAG2 using the same EM | **Consistent in spirit**; AX must run its own measurement |

## Deviations and risks

1. **Training paradigm.** The SPEC's LoRA-first local plan departs from MeMo's full-SFT primary result. The paper's own ablation reports LoRA as a weaker, architecture-sensitive alternative. Risk: the P08 feasibility gate fails for reasons specific to AX's design rather than to the MeMo concept. ADRs should say this explicitly.
2. **Model scale.** The paper has no evidence for 3B or 7B memory models. Its strongest results use 14B with full SFT on H100/H200. The 48 GB M4 Pro target is unvalidated for any MeMo configuration.
3. **Platform.** The reference code depends on CUDA (flash_attn, DeepSpeed ZeRO-2, vLLM). Apple Silicon requires a re-implementation (for example MLX-LM LoRA) and cannot reuse the code directly. Parity with the reference cannot be assumed.
4. **Data-generation cost.** The 5-step pipeline used a 32B Generator and ~150–240 GPU-h per benchmark corpus, and Step 5 is quadratic. A local AX generator of a smaller size is untested, and the cost on a laptop is unknown.
5. **Incremental updates.** MeMo's update mechanism is per-corpus training plus model merging. AX's periodic adapter retraining or merging needs its own design. Adapter-merging behaviour for LoRA is not reported in the paper; the merging experiments are on full-SFT 14B.
6. **Remote services in reference eval.** The DeepEval judge (OpenAI or Gemini) and the Gemini EM are paid external calls. Reusing them would violate the opt-in and no-silent-transfer rules unless authorised separately.
7. **Licensing of artefacts.** HF checkpoints and the dataset carry no licence. Gemma is gated under its own terms. LFM uses a custom `lfm1.0` licence. The benchmark datasets are unverified.
8. **Protocol integration.** The executive-driven multi-turn protocol needs cooperation from the external agent or an AX-side orchestrating LLM. The latter would add an inference dependency that the SPEC does not cover.
9. **Verification gaps in this round.** The GitHub API and web UI were blocked (403), so stars, releases, issues and the full file tree were not inspected. The `sft_training/` code (LoRA settings in code) was not read. The v1→v2 paper diff was not reviewed.

## Licensing decision status

| Item | Status | Reason |
|---|---|---|
| Paper text/figures | **VERIFIED: CC BY 4.0** | arXiv licence link and HTML banner |
| Reference code (`arunv3rma/MeMo` @ `a679d322…`) | **VERIFIED: MIT** | LICENSE file at `main` (fetched via raw URL; GitHub API blocked) |
| Released dataset `Glow-AI/MeMo` | **UNRESOLVED** | No licence in HF metadata, so it must be treated as all rights reserved; upstream benchmark licences also unverified |
| Released checkpoints `Glow-AI/*` | **UNRESOLVED** | No licence declared; they are also bound by base-model terms (Apache-2.0 / Gemma / LFM 1.0) |
| Base models for AX's own use | **PARTIALLY VERIFIED** | Qwen2.5-1.5B/14B are Apache-2.0 per HF metadata. The 3B and 7B candidates in the SPEC were not checked. Gemma and LFM have custom terms that were not reviewed. |

Overall: **UNRESOLVED** for data and model artefacts, and **VERIFIED** for code and paper. AX can study and reimplement the method, and can reuse MIT code with attribution. AX must not ship or train from the Glow-AI checkpoints or dataset until their licences are clarified.

## Findings

| ID | Finding | Proposed severity | Confidence | Blocking? |
|---|---|---|---|---|
| P01-F401 | Both references resolve and match: arXiv 2605.15156 v2 (20 May 2026) "MeMo: Memory as a Model", and the repo `arunv3rma/MeMo` (MIT) cross-linking it. | P5 (info) | High | No |
| P01-F402 | MeMo's primary method is full-parameter SFT of a dedicated memory model. LoRA appears only as an ablation and was weaker or architecture-sensitive. SPEC §6.1, §6.2 and P08.D default to LoRA, so an ADR must record this deviation and its expected impact on the feasibility gate. | P2 | High | No (blocks P08 ADR sign-off) |
| P01-F403 | The paper evaluates memory models of 1B/1.2B/1.5B and 14B only, with headline results at 14B. The SPEC's 3B "first meaningful prototype" and 1.5B–7B range have no reference evidence. | P2 | High | No |
| P01-F404 | The reference implementation is CUDA-bound (flash_attn, DeepSpeed, vLLM; H100/H200). There is no Apple Silicon, MLX, llama.cpp or QLoRA support, so the SPEC §6.1 target needs a re-implementation rather than reuse. | P2 | High | No |
| P01-F405 | MeMo has no periodic or scheduled consolidation. Incremental knowledge uses per-corpus SFT plus parameter-space merging. The SPEC's weekly scheduler and adapter retraining are AX extensions; §2 already labels them so. Merging of LoRA adapters is unvalidated. | P3 | High | No |
| P01-F406 | Released HF dataset and checkpoints (`Glow-AI`) have no licence. Gemma (gated) and LFM (`lfm1.0`) use custom terms, and the benchmark dataset licences are unverified. Licensing decision for artefacts: UNRESOLVED. | P1 | High | **Yes** for any use of Glow-AI artefacts or Gemma/LFM bases; no for a clean-room re-implementation on Apache-2.0 bases |
| P01-F407 | Reference evaluation uses paid external LLM judges (DeepEval with OpenAI key; paper judge Gemini-2.5-Flash-Lite) and Gemini-3-Flash as EM. Reusing them conflicts with the SPEC's no-silent-transfer and external-inference-disabled defaults, so P08.H/P15 need a local judge or explicit authorisation. | P2 | High | No |
| P01-F408 | MeMo's 3-stage protocol assumes the executive model decomposes queries and converses with the MEM. AX's executive is an external agent behind MCP/CLI, and SPEC §2/P10 does not define who runs the protocol, so a design decision is needed. | P2 | Medium | No (blocks P10 design) |
| P01-F409 | Reflection-data generation in the paper used a 32B Generator and ~150–240 GPU-h per corpus, with a quadratic Step 5. The SPEC's P07 cost and generator sizing for local hardware are unaddressed. | P3 | Medium | No |
| P01-F410 | Verification is incomplete. The GitHub API and web were blocked by session policy (403), and repo facts came from raw files plus `git ls-remote`. `sft_training/` code, releases and issues were not inspected, and the v1/v2 diff was not reviewed. Re-verify with repo access before P08.A. | P4 | High | No |
