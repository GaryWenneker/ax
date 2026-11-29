import assert from 'node:assert/strict';
import {test} from 'node:test';
import {callContext, callTotalsByEntry, formatTokens} from './callContext.ts';
import type {TraceKind} from './mcpTrace';

let seq = 0;
function step(kind: TraceKind, body: string) {
  seq += 1;
  return {id: `e${seq}`, kind, message: `[ax] 🪓 ${body}`};
}

const part = (ctx: ReturnType<typeof callContext>, key: string) => ctx?.parts.find((p) => p.key === key);

test('a full call splits into arguments, policy inject, result text and structured content', () => {
  const ctx = callContext([
    step('inbound', `inbound tool=ax_preflight args=${'a'.repeat(400)} session=s1`),
    step('internal', 'internal tool=ax_preflight keys=[inject,text] inject_chars=1200 text_chars=2000 session=s1'),
    step('outbound', 'outbound tool=ax_preflight mode=lean text_chars=2000 structured=true structured_chars=400 duration_ms=12 session=s1'),
  ]);
  assert.ok(ctx);
  assert.deepEqual(ctx.parts.map((p) => [p.key, p.chars, p.tokens, p.share]), [
    ['args', 400, 100, 14.3],
    ['inject', 1200, 300, 42.9],
    ['text', 800, 200, 28.6],
    ['structured', 400, 100, 14.3],
  ]);
  assert.equal(ctx.totalChars, 2800);
  assert.equal(ctx.totalTokens, 700);
  assert.equal(ctx.partial, false);
});

test('policy inject is never counted twice and never exceeds the returned text', () => {
  const ctx = callContext([
    step('internal', 'internal tool=ax_preflight keys=[inject] inject_chars=900 text_chars=0'),
    step('outbound', 'outbound tool=ax_preflight mode=lean text_chars=500 structured=false structured_chars=0 duration_ms=3'),
  ]);
  assert.equal(part(ctx, 'inject')?.chars, 500);
  assert.equal(part(ctx, 'text')?.chars, 0);
  assert.equal(ctx?.totalChars, 500);
});

test('truncated arguments count their full size', () => {
  const ctx = callContext([
    step('inbound', `inbound tool=ax_explore args=${'a'.repeat(3072)}…[928 more bytes] session=s1`),
  ]);
  assert.equal(part(ctx, 'args')?.chars, 4000);
});

test('an older outbound line without structured_chars reports that part as unknown', () => {
  const ctx = callContext([
    step('outbound', 'outbound tool=ax_guard mode=lean text_chars=32 structured=true duration_ms=1'),
  ]);
  const structured = part(ctx, 'structured');
  assert.equal(structured?.chars, null);
  assert.equal(structured?.tokens, null);
  assert.equal(structured?.share, null);
  assert.equal(ctx?.totalChars, 32);
  assert.equal(ctx?.partial, true);
});

test('structured=false without a size is zero, not unknown', () => {
  const ctx = callContext([
    step('outbound', 'outbound tool=ax_explore mode=lean text_chars=12 structured=false duration_ms=40'),
  ]);
  assert.equal(part(ctx, 'structured')?.chars, 0);
  assert.equal(ctx?.partial, false);
});

test('tokens round up and shares follow characters', () => {
  const ctx = callContext([
    step('outbound', 'outbound tool=ax_explore mode=lean text_chars=5 structured=false structured_chars=0 duration_ms=1'),
  ]);
  assert.equal(part(ctx, 'text')?.tokens, 2);
  assert.equal(part(ctx, 'text')?.share, 100);
  assert.equal(ctx?.totalTokens, 2);
});

test('steps without sizes give no breakdown', () => {
  assert.equal(callContext([]), null);
  assert.equal(callContext([step('policy', 'policy match ok rules=3 tool=policy')]), null);
  assert.equal(callContext([step('outbound', 'outbound tool=x mode=lean text_chars=nope structured=false')]), null);
});

test('token counts read short', () => {
  assert.equal(formatTokens(0), '0');
  assert.equal(formatTokens(999), '999');
  assert.equal(formatTokens(1000), '1K');
  assert.equal(formatTokens(3140), '3.1K');
  assert.equal(formatTokens(79_700), '79.7K');
  assert.equal(formatTokens(1_250_000), '1.3M');
});

test('each call total lands on its outbound row only', () => {
  const a = step('inbound', `inbound tool=ax_explore args=${'a'.repeat(400)}`);
  const aOut = step('outbound', 'outbound tool=ax_explore mode=lean text_chars=3600 structured=false structured_chars=0 duration_ms=4');
  const b = step('inbound', `inbound tool=ax_node args=${'a'.repeat(40)}`);
  const bMid = step('internal', 'internal tool=ax_node keys=[text] inject_chars=0 text_chars=80');
  const bOut = step('outbound', 'outbound tool=ax_node mode=lean text_chars=80 structured=false structured_chars=0 duration_ms=2');
  const open = step('inbound', `inbound tool=ax_search args=${'a'.repeat(8)}`);
  const totals = callTotalsByEntry([a, aOut, b, bMid, bOut, open]);
  assert.deepEqual([...totals], [
    [aOut.id, '≈ 1K tokens'],
    [bOut.id, '≈ 30 tokens'],
  ]);
});

test('an outbound row with no inbound before it still gets its own total', () => {
  const lone = step('outbound', 'outbound tool=ax_status mode=lean text_chars=400 structured=false structured_chars=0 duration_ms=2');
  assert.deepEqual([...callTotalsByEntry([lone])], [[lone.id, '≈ 100 tokens']]);
});
