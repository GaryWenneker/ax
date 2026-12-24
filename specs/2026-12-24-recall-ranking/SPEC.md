# Recall ranks by the words, and leaves out what is far below the best

Status: **DRAFT**. Written and built on 2026-12-24 on the owner's request of that day; it records what was built. It is not approved: capture is not approval.

The request (owner, 2026-12-24, after Phase 0 of `specs/2026-12-24-lessons-from-deja-vu` was pushed): "daarna wil ik dat je kijkt hoe het nog beter kan. haal alles uit de kast en ga maximaal door." Phase 0 had shown that `ax recall` scores below plain BM25 on both public sets. This spec is about that: what `store::recall` returns and in which order. No phase of the approved spec covers it.

## Current state

Measured on 2026-12-24 at commit `a144d16` (see EVIDENCE.md).

- `ax recall` finds 25.3% of the evidence in its first five results on the held-out half of LoCoMo and 65.0% on that of LongMemEval-S. Plain BM25 over the same documents finds 41.5% and 91.1%.
- The cause is not the full-text index. With the floor off and the vector leg out, the same recall finds 50.0% on three LoCoMo conversations where it finds 28.4% as shipped.
- The vector leg costs about 15 points. It is a hash of words and letter triples, and it was summed with the text leg at 0.5 against 0.3, so a memory the hash placed first outranked the best text match.
- The floor costs about 20 points once the order is right. It keeps a hit only when it holds at least 0.85 of the share of query words the best hit holds. One missing word of five is enough to drop a hit, whichever word it is.
- The query asks the index for the words as typed. The index holds stems next to the words, so "paintings" does not find a memory that says "painted".
- One query of explicit recall takes 139 ms on a vault of 590 memories. Of that, 60 ms is the full-text query: its filter on the hot rows makes SQLite run the match once per hot row.
- The benchmark's text stack, which ax does not serve, finds 52.0% and 95.4% on the same halves.

## What is built

All of it is in `crates/ax-memory`. The archive search (`depth=archive`) is not changed.

### 1. The text ranking orders the candidates

The text stack moved from the benchmark into `src/text_rank.rs`, and `recall` uses it (`rank_text_candidates` in `src/store.rs`). FTS5 gives up to 100 candidates in its own BM25 order. The text ranking then orders them: a BM25 score over the stemmed words and one over the words as typed, mixed 0.6 to 0.4, and a boost for a candidate that shares rare words with the best one. Its constants are the ones Phase 0 chose on the tune half.

- How common a word is, is counted among the candidates. Counting over the whole index scored the same or lower (52.5% against 53.5% on the LoCoMo tune half) and needs two more queries.
- A candidate without a score keeps the place FTS5 gave it, behind the scored ones. That happens when every word of the query is in more than half of the candidates.
- The stemmed leg reads the stored `search_text` column, so a query stems nothing but itself.
- The candidates are read whole while together they are under 1 MB; above that each gets an equal share, at least 4,000 bytes. A synced document can be 256 KB.

### 2. The vector leg adds, it no longer outranks

A memory the text leg found takes its score from the text rank alone (weight 1.0). The vector leg (weight 0.5) scores only the memories the text leg did not find; its best one stands below the first 60 text matches. The decay, the open-file boost, ACT-R and PageRank work on that score as before.

### 3. The query also asks for the stem

Each word of the query is joined by its stem. A compound such as `backup-only-token` stays the one phrase it is: its parts would each match on their own.

### 4. The floor reads the text score

A hit is left out when its text score is under 0.7 of the best hit's score (`MIN_RELATIVE_TEXT_SCORE`). The score knows a rare word from a common one, so a hit that misses "the" stays and one that misses the subject goes.

- The gates that return nothing are unchanged: no word of the query held, under a quarter of them held, or fewer than two of four or more.
- For those gates a word also counts as held when the text ranking found it in another form. Without this the memory found through its stem was dropped as if nothing matched.
- 0.7 was chosen on the tune halves as the value that returns no more results per question than the old floor did (2.80 against 3.03 on LoCoMo, 1.91 against 2.00 on LongMemEval-S). Lower values find more and return more: 0.5 finds 51% instead of 45% on LoCoMo and returns 5.3 results instead of 2.8.
- Without a text score for any hit, the old coverage rule decides.

### 5. The full-text query of explicit recall

It filters on the joined `memories` row instead of `memories_fts.rowid IN (hot rows)`. Same rows, same order, 0.85 ms instead of 60 ms on 590 memories.

### 6. The benchmark says more about recall

`recall_scorer` in the result file gets `precision` (the share of returned results that are evidence) and the `tune` and `held_out` halves. An ignored test `recall_probe` runs `store::recall` on a part of a set, for work on the ranking.

## Result

On the held-out halves, which took no part in any choice above (EVIDENCE.md has every row):

| | LoCoMo, 852 questions | LongMemEval-S, 250 questions |
|---|---|---|
| Evidence found in the first 5 | 25.3% → 44.6% | 65.0% → 80.7% |
| First result is evidence | 18.7% → 34.3% | 70.0% → 90.8% |
| Evidence in the first 5, at least one piece | 27.0% → 47.9% | 82.4% → 96.8% |
| Results per question | 3.43 → 2.80 | 2.30 → 1.89 |
| Share of results that are evidence | 8.5% → 17.7% | 51.9% → 74.4% |
| Questions with no result | 11 → 6 | 0 → 0 |
| Time per recall | 139 ms → 25 ms | 20 ms → 44 ms |

One measure got worse: the time per recall on LongMemEval-S, where a memory is a whole session of about 10 KB. The ranking reads its candidates, and that costs with their size.

The coding fixture gives the same answer on all 19 questions as before.

## Not done, and needed before a merge

`measure-on-real-sessions` asks for a replay of real sessions, old build against new, before a change to what ax sends an agent is called better. That replay is not done: the owner's sessions and vault are not in the cloud sandbox this was built in.

- A replay on a copy of `.ax`, through the hook, MCP and the CLI, with short prompts ("ja", "ga door", "gedaan"), reporting per measure old against new.
- The gates of `docs/specs/memory-delivery-EVIDENCE.md` on the live vault: delivery, abstention, block size, precision at 3.
- The full-text query on a vault with a large archive: it now starts from the match and checks every matching row, archive rows included.
- Preflight (`recall_for_prompt`) runs the same ranking; it was not measured on its own.

Until that replay is read, the public sets say the ranking is better on public sets, no more.

## What this does not do

- It does not change the archive search, the cue lookup, PMI expansion, or how many memories preflight injects.
- It does not add an embedding model. The vector leg is the hash it was.
- It does not tune the text ranking's constants again; they are Phase 0's.

## Open decisions

1. **The floor for an explicit `ax recall`.** One threshold serves preflight and an explicit recall. At 0.5 an explicit recall finds 51% instead of 45% on LoCoMo, with 5.3 results instead of 2.8. Proposal: keep one threshold until the replay shows what preflight needs; then consider a looser one for the explicit call.
2. **The candidate count.** 200 candidates find 0.9 points more than 100 on the LoCoMo tune half and cost 20% more time. Proposal: stay at 100.
3. **The time on large memories.** 44 ms per recall where memories are 10 KB each. Proposal: accept; lower the 1 MB budget if the replay shows a slow preflight.
