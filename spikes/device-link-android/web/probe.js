const byId = id => document.getElementById(id);
const invoke = window.__TAURI__.core.invoke;
let started = false;
let busy = false;
let current;
let sequence = 0;
let resumes = 0;
let generation = 0;

async function refresh() {
  if (!started || document.hidden) return;
  const request = ++generation;
  const state = await invoke('status');
  if (request !== generation || document.hidden) return;
  current = state.attempt;
  const pairing = ['Idle', 'Expired', 'Cancelled', 'Failed'].includes(state.phase) && !state.paired;
  const discovery = state.browsing ? 'Browsing local network' : 'Discovery inactive';
  const phase = state.ready ? 'Connected' : state.paired ? 'Reconnecting' : state.phase;
  byId('state').textContent = [phase, discovery, `Resumes ${resumes}`].join(' · ');
  byId('start').hidden = true;
  byId('join').hidden = !pairing;
  byId('cancel').hidden = !current || pairing || state.paired;
  byId('digits').textContent = state.number ?? '';
  byId('review').hidden = !state.number;
  byId('ping').hidden = !state.ready;
}

function report(error) {
  byId('error').textContent = typeof error === 'string' ? error : 'Probe unavailable';
}

function action(id, run) {
  byId(id).onclick = async () => {
    if (busy) return;
    busy = true;
    generation++;
    byId('error').textContent = '';
    try {
      await run();
      await refresh();
    } catch (error) {
      report(error);
    } finally {
      busy = false;
    }
  };
}

action('start', async () => {
  await invoke('start');
  started = true;
});
action('submit', () => {
  const text = byId('invite').value;
  byId('invite').value = '';
  return invoke('join', { text });
});
for (const id of ['cancel', 'approve']) {
  action(id, () => invoke('decide', { attempt: current, approve: id === 'approve' }));
}
action('ping', async () => {
  const before = performance.now();
  await invoke('exchange', { sequence: ++sequence });
  const elapsed = Math.round(performance.now() - before);
  byId('result').textContent = `Echo ${sequence} returned in ${elapsed} ms`;
});
document.addEventListener('visibilitychange', async () => {
  generation++;
  byId('invite').value = '';
  byId('digits').textContent = '';
  byId('review').hidden = true;
  if (document.hidden || !started) return;
  resumes++;
  try {
    await invoke('wake');
    await refresh();
  } catch (error) {
    report(error);
  }
});
setInterval(() => {
  if (!busy) refresh().catch(report);
}, 750);
