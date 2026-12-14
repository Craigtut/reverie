import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

function ui() {
  const html = readFileSync(new URL('web/index.html', import.meta.url), 'utf8');
  const fields = Object.fromEntries(Array.from(html.matchAll(/id="([^"]+)"/g), m => [m[1], {}]));
  const commands = [];
  let tick;
  const document = {
    hidden: false,
    getElementById: id => fields[id],
    addEventListener: (type, callback) => {
      document[type] = callback;
    },
  };
  const state = { phase: 'Idle' };
  const invoke = async (command, args) => {
    if (command === 'status') return state;
    commands.push([command, args]);
  };
  runInNewContext(readFileSync(new URL('web/probe.js', import.meta.url), 'utf8'), {
    document,
    window: { __TAURI__: { core: { invoke } } },
    performance,
    setInterval: callback => {
      tick = callback;
    },
  });
  return {
    html,
    fields,
    commands,
    document,
    state,
    refresh: async () => {
      tick();
      await new Promise(resolve => setImmediate(resolve));
    },
  };
}

test('the pairing prompt names the receiver and sends a choice for the displayed attempt', async () => {
  const { fields, html, commands, state, refresh } = ui();
  await fields.start.onclick();
  assert.equal(fields.join.hidden, false);
  fields.invite.value = 'synthetic invitation';
  await fields.submit.onclick();
  assert.equal(fields.invite.value, '');
  Object.assign(state, { phase: 'Reviewing', attempt: 'one', number: '012345' });
  await refresh();
  assert.match(html, /Desktop probe can return echo counters only/);
  assert.equal(fields.digits.textContent, '012345');
  assert.equal(fields.review.hidden, false);
  await fields.cancel.onclick();
  assert.equal(commands.at(-1)[1].attempt, 'one');
  assert.equal(commands.at(-1)[1].approve, false);
  Object.assign(state, { attempt: 'two', number: '987654' });
  await refresh();
  await fields.approve.onclick();
  assert.equal(commands.at(-1)[1].attempt, 'two');
  assert.equal(commands.at(-1)[1].approve, true);
});

test('hiding clears transient values and returning wakes without sending an echo', async () => {
  const { fields, commands, document, state } = ui();
  await fields.start.onclick();
  fields.invite.value = 'synthetic invitation';
  fields.digits.textContent = '012345';
  document.hidden = true;
  await document.visibilitychange();
  assert.equal(fields.invite.value, '');
  assert.equal(fields.digits.textContent, '');
  assert.equal(fields.review.hidden, true);
  Object.assign(state, { ready: true, paired: true, browsing: true, phase: 'Done' });
  document.hidden = false;
  await document.visibilitychange();
  assert.deepEqual(
    commands.map(([command]) => command),
    ['start', 'wake'],
  );
  assert.equal(fields.ping.hidden, false);
  await fields.ping.onclick();
  assert.equal(commands.at(-1)[0], 'exchange');
  assert.equal(commands.at(-1)[1].sequence, 1);
});
