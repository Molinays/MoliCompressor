/* MoliCompressor — Copyright © 2026 Molinays. All rights reserved.
   Proprietary software: no part may be copied, modified or redistributed
   without written permission from the author. */
'use strict';

const tauri = window.__TAURI__ || {};
const invoke = (tauri.core && tauri.core.invoke) || tauri.invoke || null;
const listen = (tauri.event && tauri.event.listen) || tauri.listen || null;

const state = {
  presets: [],
  presetId: 'max',
  outputDir: '',
  cpuMode: 'balanced',
  gpuMode: 'force',
  custom: {},
  // Personalizzazioni: vengono salvate in settings.json dal backend.
  prefs: {
    theme: 'oled',
    accent: 'blue',
    density: 'comfortable',
    motion: true,
    glow: true,
    restoreMode: 'ask',
    autoOpenOutput: false,
    confirmClear: true,
    alwaysOnTop: false,
    nameTemplate: '{name}',
    overwrite: 'replace',
  },
  pending: null,
  cores: 4,
  hardware: [],
  queue: { items: [], summary: null, running: false },
  rows: new Map(),
  advInputs: new Map(),
  infoCache: null,
  depsCache: null,
  infoLoading: false,
  logs: [],
  logOpen: false,
  logTimer: null,
  version: '',
  update: null,
  updateChecking: false,
  updateBytes: 0,
  importing: false,
};

const $ = (id) => document.getElementById(id);

/* ---------- formatting ---------- */

function formatBytes(bytes) {
  const value = Number(bytes) || 0;
  if (value < 1024) return `${Math.round(value)} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let size = value / 1024;
  let index = 0;
  while (size >= 1024 && index < units.length - 1) {
    size /= 1024;
    index += 1;
  }
  const digits = size >= 100 ? 0 : size >= 10 ? 1 : 2;
  return `${size.toFixed(digits)} ${units[index]}`;
}

function formatDuration(seconds) {
  const total = Math.max(0, Math.round(Number(seconds) || 0));
  if (total < 60) return `${total}s`;
  const minutes = Math.floor(total / 60);
  const rest = total % 60;
  if (minutes < 60) return `${minutes}m ${String(rest).padStart(2, '0')}s`;
  const hours = Math.floor(minutes / 60);
  return `${hours}h ${String(minutes % 60).padStart(2, '0')}m`;
}

function formatPercent(value) {
  return `${Math.round((Number(value) || 0) * 100)}%`;
}

function toast(message, duration = 2800) {
  const node = $('toast');
  node.textContent = message;
  node.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => {
    node.hidden = true;
  }, duration);
}

/* ---------- preset + overrides ---------- */

function currentPreset() {
  return state.presets.find((preset) => preset.id === state.presetId) || state.presets[0] || null;
}

function hasCustom() {
  return Object.keys(state.custom).length > 0;
}

function effective(key) {
  const preset = currentPreset() || {};
  const override = state.custom[key];
  if (override !== undefined && override !== '' && override !== 0) return override;
  const base = preset[key];
  return base === undefined ? '' : base;
}

function cleanupCustom() {
  const preset = currentPreset() || {};
  for (const [key, value] of Object.entries(state.custom)) {
    if (value === '' || value === 0 || value === undefined || value === preset[key]) {
      delete state.custom[key];
    }
  }
}

/* ---------- advanced panel ---------- */

const SPEEDS = [
  ['ultrafast', 'Ultrafast'],
  ['superfast', 'Superfast'],
  ['veryfast', 'Veryfast'],
  ['faster', 'Faster'],
  ['fast', 'Fast'],
  ['medium', 'Medium'],
  ['slow', 'Slow'],
  ['slower', 'Slower'],
  ['veryslow', 'Veryslow'],
  ['placebo', 'Placebo'],
  ['p1', 'NVENC p1 (fast)'],
  ['p4', 'NVENC p4'],
  ['p5', 'NVENC p5 (default)'],
  ['p7', 'NVENC p7 (slow)'],
];

function encoderOptions() {
  const options = [
    ['auto-hardware', 'Auto (GPU when available)'],
    ['libx265', 'HEVC · x265 (CPU)'],
    ['libx264', 'H.264 · x264 (CPU)'],
    ['libvpx-vp9', 'VP9 · libvpx (CPU)'],
  ];
  for (const encoder of state.hardware) {
    options.push([encoder, `${encoder} (GPU)`]);
  }
  return options;
}

function audioOn() {
  const codec = String(effective('audioCodec'));
  return codec !== 'none' && codec !== 'copy';
}

const ADV_FIELDS = [
  {
    key: 'container',
    label: 'Container',
    type: 'select',
    options: () => [['mp4', 'MP4'], ['mkv', 'MKV'], ['webm', 'WEBM']],
  },
  { key: 'videoEncoder', label: 'Video codec', type: 'select', options: encoderOptions },
  { key: 'quality', label: 'Quality (CRF / CQ)', type: 'range', min: 14, max: 40, step: 1 },
  { key: 'speed', label: 'Encoder speed', type: 'select', options: () => SPEEDS },
  {
    key: 'resolution',
    label: 'Resolution',
    type: 'select',
    options: () => [
      ['source', 'Source'],
      ['2160p', '2160p · 4K'],
      ['1440p', '1440p'],
      ['1080p', '1080p'],
      ['900p', '900p'],
      ['720p', '720p'],
      ['480p', '480p'],
      ['360p', '360p'],
    ],
  },
  {
    key: 'fps',
    label: 'Frame rate',
    type: 'select',
    options: () => [['source', 'Source'], ['60', '60'], ['30', '30'], ['25', '25'], ['24', '24']],
  },
  {
    key: 'audioCodec',
    label: 'Audio',
    type: 'select',
    options: () => [
      ['aac', 'AAC'],
      ['opus', 'Opus'],
      ['copy', 'Copy (no re-encode)'],
      ['none', 'None'],
    ],
  },
  {
    key: 'audioBitrate',
    label: 'Audio bitrate',
    type: 'range',
    min: 64,
    max: 320,
    step: 16,
    unit: ' kbps',
    when: audioOn,
  },
  {
    key: 'audioSampleRate',
    label: 'Sample rate',
    type: 'select',
    options: () => [['48000', '48 kHz'], ['44100', '44.1 kHz'], ['32000', '32 kHz']],
    when: audioOn,
  },
  {
    key: 'audioChannels',
    label: 'Channels',
    type: 'select',
    options: () => [['source', 'Source'], ['stereo', 'Stereo'], ['mono', 'Mono']],
    when: audioOn,
  },
  {
    key: 'audioTracks',
    label: 'Tracks to export',
    type: 'select',
    options: () => [
      ['first', 'Primary only'],
      ['all', 'All tracks'],
      ['merge', 'Merge all into one'],
      ['custom', 'Custom selection'],
    ],
    when: audioOn,
  },
  {
    key: 'audioSelection',
    label: 'Track numbers',
    type: 'text',
    placeholder: '1,3  (1 = first track)',
    when: () => String(effective('audioTracks')) === 'custom',
  },
  {
    key: 'subtitles',
    label: 'Subtitles',
    type: 'select',
    options: () => [
      ['auto', 'Auto (keep in MKV)'],
      ['keep', 'Keep all'],
      ['none', 'Remove'],
    ],
  },
  {
    key: 'metadata',
    label: 'Metadata',
    type: 'select',
    options: () => [['keep', 'Keep'], ['strip', 'Strip']],
  },
  {
    key: 'faststart',
    label: 'Web fast start',
    type: 'select',
    options: () => [['on', 'On'], ['off', 'Off']],
    when: () => String(effective('container')) === 'mp4',
  },
  {
    key: 'deinterlace',
    label: 'Deinterlace',
    type: 'select',
    options: () => [['off', 'Off'], ['on', 'Yadif']],
  },
  {
    key: 'denoise',
    label: 'Light denoise',
    type: 'select',
    options: () => [['off', 'Off'], ['on', 'On']],
  },
  {
    key: 'keyint',
    label: 'Keyframe every',
    type: 'number',
    min: 0,
    max: 600,
    step: 10,
    unit: ' frames',
  },
  {
    key: 'maxrate',
    label: 'Max bitrate',
    type: 'number',
    min: 0,
    max: 100000,
    step: 500,
    unit: ' kbps',
  },
  { key: 'imageQuality', label: 'Photo quality', type: 'range', min: 1, max: 12, step: 1 },
  { key: 'imageMaxEdge', label: 'Photo max edge', type: 'number', min: 640, max: 7680, step: 160, unit: ' px' },
  {
    key: 'params',
    label: 'Encoder parameters',
    type: 'text',
    placeholder: 'aq-strength=1.2:deblock=1,1',
  },
];

function fieldLayout(field) {
  if (field.type === 'range') return ' wide';
  if (field.type === 'text') return ' full';
  return '';
}

function fieldValueLabel(field, value) {
  if (field.type === 'range' || field.type === 'number') return `${value}${field.unit || ''}`;
  if (field.type === 'select') {
    const found = field.options().find((option) => String(option[0]) === String(value));
    return found ? found[1] : value;
  }
  return value;
}

function buildAdvanced() {
  const grid = $('advGrid');
  grid.textContent = '';
  state.advInputs.clear();

  for (const field of ADV_FIELDS) {
    const wrap = document.createElement('div');
    wrap.className = `adv-field${fieldLayout(field)}`;

    const label = document.createElement('label');
    label.className = 'adv-label';
    const name = document.createElement('span');
    name.textContent = field.label;
    const value = document.createElement('b');
    label.append(name, value);

    let input;
    if (field.type === 'select') {
      input = document.createElement('select');
      for (const [optionValue, optionLabel] of field.options()) {
        const option = document.createElement('option');
        option.value = optionValue;
        option.textContent = optionLabel;
        input.append(option);
      }
    } else {
      input = document.createElement('input');
      input.type = field.type;
      if (field.type === 'range' || field.type === 'number') {
        input.min = field.min;
        input.max = field.max;
        input.step = field.step;
      }
      if (field.placeholder) input.placeholder = field.placeholder;
    }
    input.id = `adv-${field.key}`;
    input.spellcheck = false;

    const apply = () => {
      let next = input.value;
      if (field.type === 'range' || field.type === 'number') next = Number(next) || 0;
      if (field.type === 'text' && !String(next).trim()) next = '';
      if (next === '' || next === 0) delete state.custom[field.key];
      else state.custom[field.key] = next;
      cleanupCustom();
      syncAdvanced();
      persist();
      scheduleEstimate();
    };

    input.addEventListener(field.type === 'select' ? 'change' : 'input', apply);

    wrap.append(label, input);
    if (field.when) wrap.hidden = !field.when();
    grid.append(wrap);
    state.advInputs.set(field.key, { input, value, field, wrap });
  }
  syncAdvanced();
}

function syncAdvanced() {
  for (const [key, entry] of state.advInputs) {
    const value = effective(key);
    if (entry.input.value !== String(value)) entry.input.value = String(value);
    entry.value.textContent = fieldValueLabel(entry.field, value);
    entry.value.classList.toggle('on', state.custom[key] !== undefined);
    if (entry.field.when) entry.wrap.hidden = !entry.field.when();
  }
  const custom = hasCustom();
  const label = $('advState');
  label.textContent = custom ? 'Custom overrides' : 'Preset values';
  label.classList.toggle('on', custom);
  $('btnResetCustom').hidden = !custom;
  updateHeader();
}

function codecLabel(encoder, gpuMode) {
  const value = String(encoder);
  const name = value.includes('265') || value.includes('hevc')
    ? 'HEVC'
    : value.includes('264') || value.includes('h264')
      ? 'H.264'
      : value.includes('av1')
        ? 'AV1'
        : value.includes('vp9')
          ? 'VP9'
          : 'Auto';
  const onGpu =
    gpuMode === 'force' &&
    (value.includes('nvenc') ||
      value.includes('qsv') ||
      value.includes('amf') ||
      value === 'auto-hardware');
  return onGpu && name !== 'Auto' ? `${name} · GPU` : name;
}

function updateHeader() {
  const preset = currentPreset();
  if (!preset) return;
  const quality = effective('quality');
  const resolution = String(effective('resolution'));
  const res = resolution === 'source' ? 'source' : resolution;
  const container = String(effective('container')).toUpperCase();
  $('brandSub').textContent = `${preset.name} · ${codecLabel(effective('videoEncoder'), state.gpuMode)} · CRF ${quality} · ${res} · ${container}${
    hasCustom() ? ' · custom' : ''
  }`;
  $('gpuHint').textContent =
    state.gpuMode === 'force'
      ? state.hardware.length
        ? `${state.hardware[0]} · GPU forced`
        : 'no GPU detected'
      : 'CPU only (x265)';
}

function resetCustom() {
  state.custom = {};
  syncAdvanced();
  persist();
  scheduleEstimate();
  toast('Preset settings restored');
}

let estimateTimer = null;
function scheduleEstimate() {
  clearTimeout(estimateTimer);
  estimateTimer = setTimeout(() => {
    invoke('estimate_plan', { presetId: state.presetId, custom: state.custom }).catch(() => {});
  }, 250);
}

function persist() {
  invoke('save_settings_cmd', {
    outputDir: state.outputDir,
    presetId: state.presetId,
    cpuMode: state.cpuMode,
    gpuMode: state.gpuMode,
    custom: state.custom,
    prefs: state.prefs,
  }).catch(() => {});
}

/* ---------- settings ---------- */

const TEMPLATE_PRESETS = ['{name}', '{name}-compressed', '{name}-{preset}', '{name}-crf{crf}', '{name}-{date}'];

function applyPrefs() {
  const root = document.body;
  root.dataset.theme = state.prefs.theme;
  root.dataset.accent = state.prefs.accent;
  root.dataset.density = state.prefs.density;
  root.dataset.motion = state.prefs.motion ? 'on' : 'off';
  root.dataset.glow = state.prefs.glow ? 'on' : 'off';
}

function syncSettings() {
  const group = (id, key) => {
    for (const button of $(id).querySelectorAll('.seg, .swatch')) {
      button.classList.toggle('active', button.dataset.value === state.prefs[key]);
    }
  };
  group('setTheme', 'theme');
  group('setAccent', 'accent');
  group('setDensity', 'density');
  group('setRestore', 'restoreMode');
  group('setOverwrite', 'overwrite');

  $('setGlow').checked = Boolean(state.prefs.glow);
  $('setMotion').checked = Boolean(state.prefs.motion);
  $('setAutoOpen').checked = Boolean(state.prefs.autoOpenOutput);
  $('setConfirm').checked = Boolean(state.prefs.confirmClear);
  $('setOnTop').checked = Boolean(state.prefs.alwaysOnTop);

  const template = state.prefs.nameTemplate;
  const known = TEMPLATE_PRESETS.includes(template);
  $('setTemplate').value = known ? template : 'custom';
  const custom = $('setTemplateCustom');
  custom.hidden = known;
  if (!known) custom.value = template;

  $('restoreHint').textContent =
    {
      ask: "The app asks before bringing yesterday's queue back.",
      auto: 'The queue of the last session restarts on its own at startup.',
      never: 'The queue of the last session is discarded at startup.',
    }[state.prefs.restoreMode] || '';
}

function setPref(key, value) {
  state.prefs[key] = value;
  applyPrefs();
  syncSettings();
  persist();
}

/* ---------- presets ---------- */

function renderPresets() {
  const container = $('presets');
  container.textContent = '';
  for (const preset of state.presets) {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = `preset${preset.id === state.presetId ? ' active' : ''}`;

    const top = document.createElement('div');
    top.className = 'preset-top';
    const name = document.createElement('span');
    name.className = 'preset-name';
    name.textContent = preset.name;
    const badge = document.createElement('span');
    badge.className = 'preset-badge';
    badge.textContent = preset.badge;
    top.append(name, badge);

    const desc = document.createElement('p');
    desc.className = 'preset-desc';
    desc.textContent = preset.description;

    button.append(top, desc);
    button.addEventListener('click', () => {
      if (state.queue.running) {
        toast('Wait for the current compression to finish before switching preset');
        return;
      }
      state.presetId = preset.id;
      persist();
      renderPresets();
      syncAdvanced();
      scheduleEstimate();
    });
    container.append(button);
  }
}

function renderCpuHint() {
  const threads = state.cpuMode === 'max' ? state.cores : Math.max(2, state.cores - 2);
  $('cpuHint').textContent = state.cpuMode === 'max' ? `${state.cores} threads` : `${threads} threads`;
}

/* ---------- queue ---------- */

function statusLabel(item) {
  if (item.status === 'running') return 'Running';
  if (item.status === 'done') return 'Done';
  if (item.status === 'error') return 'Error';
  if (item.status === 'canceled') return 'Canceled';
  return 'Queued';
}

function itemEta(item) {
  if (item.status === 'done' || item.status === 'error' || item.status === 'canceled') return '—';
  if (item.status === 'queued') return 'waiting';
  if (Number.isFinite(item.eta)) return formatDuration(item.eta);
  return '…';
}

function splitRel(rel) {
  // Windows usa \\, Linux /: la riga della coda deve restare leggibile su
  // entrambi.
  const separator = Math.max(rel.lastIndexOf('\\'), rel.lastIndexOf('/')) + 1;
  return {
    directory: separator ? rel.slice(0, separator - 1) : '',
    base: separator ? rel.slice(separator) : rel,
  };
}

function createRow(item) {
  const li = document.createElement('li');
  li.className = 'row';

  const kind = document.createElement('span');
  kind.className = 'c-kind';

  const name = document.createElement('div');
  name.className = 'c-name';
  const title = document.createElement('span');
  title.className = 'n';
  const path = document.createElement('span');
  path.className = 'p';
  name.append(title, path);

  const progress = document.createElement('div');
  progress.className = 'c-progress';
  const bar = document.createElement('div');
  bar.className = 'bar';
  const fill = document.createElement('i');
  bar.append(fill);
  const pct = document.createElement('span');
  pct.className = 'c-pct';
  progress.append(bar, pct);

  const size = document.createElement('span');
  size.className = 'c-size';
  const eta = document.createElement('span');
  eta.className = 'c-eta';
  const status = document.createElement('span');
  status.className = 'c-status';

  const actions = document.createElement('div');
  actions.className = 'c-actions';

  const open = document.createElement('button');
  open.type = 'button';
  open.className = 'c-open';
  open.textContent = '↗';
  open.title = 'Open compressed file in folder';
  open.setAttribute('aria-label', 'Open compressed file in folder');
  open.addEventListener('click', (event) => {
    event.stopPropagation();
    if (!li._item || li._item.status !== 'done' || !li._item.output) return;
    invoke('reveal', { target: li._item.output })
      .then((revealed) => {
        if (!revealed) toast('Compressed file could not be found');
      })
      .catch((error) => toast(String(error)));
  });

  const cancel = document.createElement('button');
  cancel.type = 'button';
  cancel.className = 'c-cancel';
  cancel.textContent = '×';
  cancel.title = 'Cancel this file';
  cancel.addEventListener('click', (event) => {
    event.stopPropagation();
    if (!li._item) return;
    invoke('cancel_item', { id: li._item.id }).catch((error) => toast(String(error)));
  });

  actions.append(open, cancel);
  li.append(kind, name, progress, size, eta, status, actions);
  li.addEventListener('dblclick', () => {
    if (li._item && li._item.status === 'done') {
      invoke('reveal', { target: li._item.output }).catch(() => {});
    }
  });
  actions.addEventListener('dblclick', (event) => event.stopPropagation());

  li._parts = { kind, title, path, fill, pct, size, eta, status, open, cancel };
  return li;
}

function updateRow(li, item) {
  li._item = item;
  const parts = li._parts;
  li.className = `row ${item.status}`;

  const { directory, base } = splitRel(item.rel || '');
  if (parts.title.textContent !== base) parts.title.textContent = base;
  if (parts.path.textContent !== directory) parts.path.textContent = directory;

  parts.kind.textContent = item.kind === 'video' ? 'VID' : 'IMG';
  parts.kind.className = `c-kind${item.kind === 'video' ? ' video' : ''}`;

  const ratio = item.status === 'done' ? 1 : Math.min(1, item.progress || 0);
  parts.fill.style.width = `${Math.round(ratio * 100)}%`;
  parts.pct.textContent = item.status === 'done' ? '100%' : `${Math.round(ratio * 100)}%`;

  if (item.status === 'done') {
    parts.size.textContent = `${formatBytes(item.srcSize)} → ${formatBytes(item.outSize)}${
      item.saved != null ? ` (-${formatPercent(item.saved)})` : ''
    }`;
  } else if (item.status === 'error') {
    parts.size.textContent = item.error || 'error';
  } else {
    parts.size.textContent = formatBytes(item.srcSize);
    if (item.predicted > 0) parts.size.textContent += ` → ~${formatBytes(item.predicted)}`;
    else if (item.duration > 0) parts.size.textContent += ` · ${formatDuration(item.duration)}`;
  }

  parts.eta.textContent = itemEta(item);
  parts.status.textContent = statusLabel(item);
  parts.status.className = `c-status ${item.status}`;

  const cancelable = item.status === 'queued' || item.status === 'running';
  parts.open.disabled = item.status !== 'done' || !item.output;
  parts.cancel.disabled = !cancelable;
  parts.cancel.title = cancelable
    ? item.status === 'running'
      ? 'Cancel this file and continue with the next one'
      : 'Remove this file from the queue'
    : 'Nothing to cancel';
}

function renderQueue(items) {
  const list = $('queueList');
  const seen = new Set();

  for (const item of items) {
    seen.add(item.id);
    let row = state.rows.get(item.id);
    if (!row) {
      row = createRow(item);
      state.rows.set(item.id, row);
      list.append(row);
    }
    updateRow(row, item);
  }

  for (const [id, row] of state.rows) {
    if (seen.has(id)) continue;
    row.remove();
    state.rows.delete(id);
  }

  $('queueEmpty').hidden = items.length > 0;
}

function renderSummary(summary) {
  if (!summary) return;
  $('statFiles').textContent = `${summary.done}/${summary.total}`;
  $('statBefore').textContent = formatBytes(summary.doneSrcBytes);
  $('statPredicted').textContent = summary.predictedBytes
    ? `~${formatBytes(summary.predictedBytes)}`
    : '—';
  $('statAfter').textContent = formatBytes(summary.doneOutBytes);
  $('statSaved').textContent =
    summary.doneSrcBytes > 0 ? `-${formatPercent(summary.savedPercent)}` : '—';
  $('queueBar').style.width = `${Math.round(summary.progress * 100)}%`;
  $('tabBadge').textContent = String(summary.total);
  $('tabBadge').hidden = summary.total === 0;

  const eta = summary.etaSeconds;
  if (state.queue.running && Number.isFinite(eta)) {
    $('queueEta').textContent = formatDuration(eta);
    $('queueEtaSub').textContent = summary.running > 0 ? 'file in progress' : `${summary.queued} waiting`;
  } else if (summary.total > 0 && summary.queued === 0 && summary.running === 0) {
    $('queueEta').textContent = '0s';
    $('queueEtaSub').textContent = summary.error > 0 ? `${summary.error} failed` : 'completed';
  } else {
    $('queueEta').textContent = '—';
    $('queueEtaSub').textContent = 'waiting';
  }

  const queued = summary.queued || 0;
  $('btnStart').disabled = state.queue.running || queued === 0;
  $('btnStartSub').textContent =
    queued === 0 ? (state.queue.running ? 'running' : 'No files') : `${queued} queued`;
  $('btnCancel').hidden = !state.queue.running;
  $('btnRetryFailed').disabled = (summary.error || 0) + (summary.canceled || 0) === 0;
  $('btnClear').disabled = state.queue.running || summary.total === 0;
  $('btnCancelAll').disabled = !state.queue.running && queued === 0;

  $('queuePeekText').textContent =
    summary.total === 0
      ? 'Queue is empty'
      : `${summary.total} files · ${formatBytes(summary.srcBytes)}${
          summary.predictedBytes ? ` → ~${formatBytes(summary.predictedBytes)}` : ''
        }${Number.isFinite(eta) && state.queue.running ? ` · ${formatDuration(eta)} left` : ''}`;
}

function applyState(next) {
  if (!next) return;
  const wasRunning = state.queue.running;
  state.queue = next;
  renderQueue(next.items || []);
  renderSummary(next.summary);
  // "Open output folder when done": una volta sola, appena la coda finisce.
  if (wasRunning && !next.running && state.prefs.autoOpenOutput) {
    const done = (next.summary && next.summary.done) || 0;
    if (done > 0) invoke('reveal', { target: state.outputDir }).catch(() => {});
  }
}

/* ---------- views ---------- */

function switchView(view) {
  state.view = view;
  $('viewEncode').hidden = view !== 'encode';
  $('viewQueue').hidden = view !== 'queue';
  $('viewSettings').hidden = view !== 'settings';
  $('viewInfo').hidden = view !== 'info';
  for (const tab of $('tabs').querySelectorAll('.tab')) {
    tab.classList.toggle('active', tab.dataset.view === view);
  }
  if (view === 'info') {
    if (state.infoCache) {
      renderInfo(state.infoCache);
      if (state.depsCache) renderDeps(state.depsCache);
    } else {
      showInfoLoading();
      refreshInfo();
    }
  }
}

/* ---------- import ---------- */

function showImport(visible) {
  state.importing = visible;
  $('importPanel').hidden = !visible;
  $('drop').classList.toggle('importing', visible);
  if (!visible) {
    $('importBar').parentElement.classList.remove('indeterminate');
    $('importBar').style.width = '0%';
  }
}

/// L'importazione legge ogni file con ffprobe: qui si vede a che punto è,
/// invece di guardare una finestra che sembra bloccata.
function applyImportProgress(payload) {
  if (!payload) return;
  if (!state.importing) showImport(true);
  const bar = $('importBar');
  const found = payload.found || 0;
  const total = payload.total || 0;
  const done = payload.done || 0;
  if (payload.phase === 'probe') {
    bar.parentElement.classList.remove('indeterminate');
    bar.style.width = total ? `${Math.max(4, Math.round((done / total) * 100))}%` : '0%';
    $('importTitle').textContent = 'Reading media info';
    $('importCount').textContent = `${done} / ${total}`;
    $('importStage').textContent = 'One file at a time, so the window stays responsive';
  } else {
    bar.parentElement.classList.add('indeterminate');
    $('importTitle').textContent = 'Scanning folders';
    $('importCount').textContent = `${found} found`;
    $('importStage').textContent = 'Counting videos and photos…';
  }
}

async function addPaths(paths) {
  if (!Array.isArray(paths) || !paths.length) return;
  if (state.importing) return;
  const startedAt = Date.now();
  showImport(true);
  applyImportProgress({ phase: 'scan', found: 0 });
  try {
    const result = await invoke('add_sources', {
      sources: paths,
      outputDir: state.outputDir,
      presetId: state.presetId,
      custom: state.custom,
      prefs: state.prefs,
    });
    if (result.added === 0) toast('No new videos or photos found');
    else if (result.skipped > 0) toast(`${result.added} added · ${result.skipped} already queued`);
    if (result.added > 0) scheduleEstimate();
  } catch (error) {
    toast(String(error));
  } finally {
    // Su pochi file l'animazione durerebbe un lampo: la si tiene un attimo.
    const elapsed = Date.now() - startedAt;
    if (elapsed < 480) await new Promise((resolve) => setTimeout(resolve, 480 - elapsed));
    showImport(false);
  }
}

/* ---------- start ---------- */

async function start(autoResume = false) {
  if (state.queue.running) return;
  if (!currentPreset()) return;
  $('btnStart').disabled = true;
  try {
    await invoke('start_queue', {
      presetId: state.presetId,
      outputDir: state.outputDir,
      cpuMode: state.cpuMode,
      gpuMode: state.gpuMode,
      custom: state.custom,
      prefs: state.prefs,
    });
    switchView('queue');
  } catch (error) {
    toast(String(error));
    if (autoResume) $('queueEtaSub').textContent = 'waiting';
  }
}

function renderGpu(list) {
  const badge = $('gpuBadge');
  if (!list) return;
  state.hardware = list;
  if (list.length) {
    badge.textContent = `GPU · ${list[0]}`;
    badge.classList.add('ok');
    badge.title = list.join(' · ');
  } else {
    badge.textContent = 'CPU · x265';
    badge.classList.remove('ok');
    badge.title = 'No hardware encoder detected: falling back to the CPU';
  }
  buildAdvanced();
  updateHeader();
}

/* ---------- info ---------- */

function showInfoLoading() {
  const gpu = $('gpuList');
  const deps = $('depList');
  if (gpu && !gpu.childElementCount) {
    const note = document.createElement('div');
    note.className = 'info-note';
    note.textContent = 'Scanning hardware…';
    gpu.append(note);
  }
  if (deps && !deps.childElementCount) {
    const note = document.createElement('div');
    note.className = 'dep-detail';
    note.textContent = 'Checking dependencies…';
    deps.append(note);
  }
}

/// La scansione hardware costa qualche centinaio di ms: la facciamo una volta
/// in background all'avvio, così la scheda Info è completa al primo click.
async function refreshInfo() {
  if (state.infoLoading) return;
  state.infoLoading = true;
  try {
    const [info, deps] = await Promise.all([invoke('system_info'), invoke('check_dependencies')]);
    if (info) state.infoCache = info;
    state.depsCache = deps || [];
    renderInfo(state.infoCache);
    renderDeps(state.depsCache);
  } catch (error) {
    toast(String(error));
  } finally {
    state.infoLoading = false;
  }
}

async function loadInfo(force = false) {
  if (!force && state.infoCache) {
    renderInfo(state.infoCache);
    if (state.depsCache) renderDeps(state.depsCache);
    return;
  }
  if (state.infoCache) renderInfo(state.infoCache);
  else showInfoLoading();
  await refreshInfo();
}

function kvRow(label, value) {
  const row = document.createElement('div');
  row.className = 'kv-row';
  const key = document.createElement('span');
  key.className = 'k';
  key.textContent = label;
  const val = document.createElement('span');
  val.className = 'v';
  val.textContent = value !== undefined && value !== null && String(value).trim() ? String(value) : '—';
  row.append(key, val);
  return row;
}

function renderInfo(info) {
  if (!info) return;
  const list = $('gpuList');
  list.textContent = '';

  const gpus = info.gpus || [];
  if (!gpus.length) {
    const empty = document.createElement('div');
    empty.className = 'info-note';
    empty.textContent = 'No GPU detected. Compression falls back to the CPU encoder.';
    list.append(empty);
  }
  for (const gpu of gpus) {
    const card = document.createElement('div');
    card.className = 'gpu-card';
    const name = document.createElement('div');
    name.className = 'name';
    name.textContent = gpu.name;
    const meta = document.createElement('div');
    meta.className = 'meta';
    if (gpu.driver) meta.append(`driver ${gpu.driver}`);
    if (gpu.memoryMb) meta.append(`${Math.round(gpu.memoryMb)} MB`);
    card.append(name, meta);
    list.append(card);
  }

  const chips = document.createElement('div');
  chips.className = 'enc-chips';
  const encoders = info.encoders || [];
  if (!encoders.length) {
    const none = document.createElement('span');
    none.className = 'enc off';
    none.textContent = 'no hardware encoder';
    chips.append(none);
  }
  for (const encoder of encoders) {
    const chip = document.createElement('span');
    chip.className = 'enc';
    chip.textContent = encoder;
    chips.append(chip);
  }
  list.append(chips);

  $('gpuNote').textContent =
    state.gpuMode === 'force'
      ? encoders.length
        ? `Max GPU is on: HEVC jobs are encoded with ${encoders[0]}, H.264 jobs with the matching hardware encoder, and decoding uses the GPU too.`
        : 'Max GPU is on but no hardware encoder answered the test: jobs run on x265 until one is available.'
      : 'CPU only mode: jobs are encoded with x265/x264 on the CPU.';

  const sys = $('sysList');
  sys.textContent = '';
  sys.append(
    kvRow('App', info.version),
    kvRow('OS', info.os),
    kvRow('Arch', info.arch),
    kvRow('CPU', info.cpu),
    kvRow('Cores', info.cores),
    kvRow('RAM', info.ramGb ? `${info.ramGb} GB` : ''),
    kvRow('FFmpeg', info.ffmpegVersion),
    kvRow('Engine path', info.ffmpegPath),
    kvRow('Data folder', info.dataDir),
  );
}

function renderDeps(deps) {
  const list = $('depList');
  list.textContent = '';
  for (const dep of deps || []) {
    const row = document.createElement('div');
    row.className = 'dep-row';

    const dot = document.createElement('span');
    dot.className = `dot ${dep.status}`;

    const main = document.createElement('div');
    main.className = 'dep-main';
    const name = document.createElement('div');
    name.className = 'dep-name';
    name.textContent = dep.name;
    const detail = document.createElement('div');
    detail.className = 'dep-detail';
    detail.textContent = dep.detail || '';
    detail.title = dep.path || dep.detail || '';
    main.append(name, detail);

    row.append(dot, main);

    if (dep.action) {
      const action = document.createElement('button');
      action.className = 'btn tiny';
      action.textContent = dep.action === 'install' ? 'Install' : 'Download';
      action.addEventListener('click', async () => {
        action.disabled = true;
        $('depProgress').hidden = false;
        $('depBar').parentElement.classList.add('indeterminate');
        $('depStage').textContent = `Preparing ${dep.name}…`;
        try {
          await invoke('install_component', { id: dep.id });
        } catch (error) {
          toast(String(error));
          $('depProgress').hidden = true;
          action.disabled = false;
        }
      });
      row.append(action);
    }
    list.append(row);
  }
}

/* ---------- console ---------- */

function renderLogs() {
  const body = $('consoleBody');
  const lines = state.logs.slice(-800);
  body.textContent = '';
  const fragment = document.createDocumentFragment();
  for (const line of lines) {
    const row = document.createElement('div');
    row.className = 'log-line';
    if (line.startsWith('✖') || line.startsWith('!')) row.classList.add('bad');
    else if (line.startsWith('✔') || line.startsWith('→') || line.startsWith('──'))
      row.classList.add('good');
    else if (line.startsWith('$')) row.classList.add('cmd');
    row.textContent = line;
    fragment.append(row);
  }
  body.append(fragment);
  body.scrollTop = body.scrollHeight;
  $('consoleCount').textContent = state.logs.length ? `${state.logs.length} lines` : 'empty';
}

async function refreshLogs() {
  try {
    const lines = await invoke('get_logs');
    if (!Array.isArray(lines)) return;
    // Ricostruisce solo quando cambia qualcosa: 800 righe ogni 900 ms sono
    // leggere, ricostruirle a vuoto no.
    if (lines.length !== state.logs.length || (lines.length && lines[lines.length - 1] !== state.logs[state.logs.length - 1])) {
      state.logs = lines;
      renderLogs();
    }
  } catch {
    /* la console non deve mai bloccare la UI */
  }
}

function toggleConsole(force) {
  const panel = $('console');
  const open = force === undefined ? panel.hidden : force;
  state.logOpen = open;
  panel.hidden = !open;
  document.body.classList.toggle('console-open', open);
  clearInterval(state.logTimer);
  state.logTimer = null;
  if (open) {
    renderLogs();
    refreshLogs();
    state.logTimer = setInterval(refreshLogs, 900);
  }
}

function applyDepProgress(payload) {
  if (!payload) return;
  const panel = $('depProgress');
  const bar = $('depBar');
  panel.hidden = false;
  $('depStage').textContent = payload.stage || 'Working…';
  if (payload.done) {
    bar.parentElement.classList.remove('indeterminate');
    bar.style.width = payload.percent ? `${payload.percent}%` : '100%';
    setTimeout(() => {
      panel.hidden = true;
      bar.style.width = '0%';
      loadInfo(true);
    }, 900);
  } else {
    bar.parentElement.classList.add('indeterminate');
  }
}

/* ---------- updates ---------- */

function shortError(error) {
  const text = String(error && error.message ? error.message : error).replace(/\s+/g, ' ');
  return text.length > 220 ? `${text.slice(0, 220)}…` : text;
}

function setUpdateState(text) {
  $('updateState').textContent = text;
}

async function checkUpdates(manual = false) {
  if (state.updateChecking) return;
  state.updateChecking = true;
  $('btnCheckUpdate').disabled = true;
  setUpdateState('Checking…');
  try {
    const update = await invoke('check_update');
    if (!update) {
      state.update = null;
      $('updateChip').hidden = true;
      $('btnInstallUpdate').hidden = true;
      $('updateBarWrap').hidden = true;
      setUpdateState('Up to date');
      $('updateVersion').textContent = `v${state.version || '—'}`;
      $('updateNote').textContent = 'You are running the latest published version.';
      if (manual) toast('You are on the latest version');
    } else {
      state.update = update;
      $('updateState').textContent = `v${update.version} available`;
      $('updateVersion').textContent = `v${state.version} → v${update.version}`;
      $('updateNote').textContent = update.notes
        ? String(update.notes).trim().slice(0, 500)
        : 'A new version is ready to install.';
      $('btnInstallUpdate').hidden = false;
      $('btnInstallUpdate').disabled = false;
      $('btnInstallUpdate').textContent = `Update to v${update.version}`;
      $('updateChip').hidden = false;
      $('updateChip').textContent = `Update v${update.version}`;
      if (manual) toast(`Version ${update.version} is available`);
    }
  } catch (error) {
    state.update = null;
    $('updateChip').hidden = true;
    $('btnInstallUpdate').hidden = true;
    setUpdateState('Check failed');
    $('updateNote').textContent = `No release reachable yet (Molinays/MoliCompressor). ${shortError(error)}`;
    if (manual) toast('No releases published yet', 5000);
  } finally {
    state.updateChecking = false;
    $('btnCheckUpdate').disabled = false;
  }
}

function applyUpdateProgress(payload) {
  if (!payload || !state.update) return;
  state.updateBytes += payload.chunk || 0;
  const total = payload.total || 0;
  const percent = total > 0 ? Math.min(99, Math.round((state.updateBytes / total) * 100)) : 0;
  $('updateBarWrap').hidden = false;
  $('updateBar').style.width = `${percent}%`;
  setUpdateState(total > 0 ? `Downloading ${percent}%` : 'Downloading…');
}

async function installUpdate() {
  if (!state.update) return;
  const button = $('btnInstallUpdate');
  button.disabled = true;
  $('updateBarWrap').hidden = false;
  $('updateBar').style.width = '0%';
  state.updateBytes = 0;
  setUpdateState('Downloading…');
  try {
    // Il backend scarica, verifica la firma e avvia l'installer: su Windows
    // l'app viene chiusa e riaperta dall'installer stesso.
    await invoke('install_update');
    $('updateBar').style.width = '100%';
    setUpdateState('Installing…');
  } catch (error) {
    button.disabled = false;
    setUpdateState('Update failed');
    $('updateNote').textContent = shortError(error);
    toast(`Update failed: ${shortError(error)}`, 7000);
  }
}

/* ---------- events ---------- */

function wireEvents() {
  $('btnPickFiles').addEventListener('click', async () => {
    const paths = await invoke('pick_files');
    addPaths(paths);
  });

  $('btnPickFolder').addEventListener('click', async () => {
    const paths = await invoke('pick_folder');
    if (paths) addPaths(Array.isArray(paths) ? paths : [paths]);
  });

  $('btnOutput').addEventListener('click', async () => {
    const picked = await invoke('pick_output', { current: state.outputDir });
    if (!picked) return;
    state.outputDir = picked;
    $('outputDir').value = picked;
    persist();
  });

  $('btnOpenOutput').addEventListener('click', () => {
    invoke('reveal', { target: state.outputDir }).catch(() => {});
  });

  $('btnStart').addEventListener('click', () => start());
  $('btnCancel').addEventListener('click', () => invoke('cancel_queue'));
  $('btnGoQueue').addEventListener('click', () => switchView('queue'));
  $('btnResetCustom').addEventListener('click', resetCustom);

  $('btnRescanGpu').addEventListener('click', async () => {
    const list = await invoke('scan_hardware');
    renderGpu(list);
    loadInfo(true);
  });

  $('btnCheckDeps').addEventListener('click', () => loadInfo(true));
  $('btnCheckUpdate').addEventListener('click', () => checkUpdates(true));
  $('btnInstallUpdate').addEventListener('click', installUpdate);
  $('updateChip').addEventListener('click', () => switchView('info'));

  for (const id of ['btnConsole', 'btnConsoleQueue']) {
    $(id).addEventListener('click', () => toggleConsole());
  }
  $('btnConsoleClose').addEventListener('click', () => toggleConsole(false));
  $('btnConsoleClear').addEventListener('click', async () => {
    try {
      await invoke('clear_logs');
    } catch {
      /* niente da segnalare */
    }
    state.logs = [];
    renderLogs();
  });
  $('btnConsoleCopy').addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(state.logs.join('\n'));
      toast('Console copied');
    } catch {
      toast('Copy unavailable');
    }
  });

  // Il webview mostrava il menu nativo con "Reload": qui non serve a nulla.
  window.addEventListener('contextmenu', (event) => event.preventDefault());

  $('btnCancelAll').addEventListener('click', async () => {
    await invoke('cancel_queue');
    toast('Queue stopped');
  });

  $('btnRetryFailed').addEventListener('click', async () => {
    const count = await invoke('retry_failed');
    if (count) toast(`${count} files queued again`);
  });

  $('btnClear').addEventListener('click', async () => {
    if (state.prefs.confirmClear && state.queue.items.length > 0) {
      const ok = await askConfirm(
        'Clear the queue?',
        'Every row is removed from the list. Files already compressed on disk are not deleted.',
        'Clear queue',
      );
      if (!ok) return;
    }
    const cleared = await invoke('clear_queue');
    if (!cleared) return;
    for (const row of state.rows.values()) row.remove();
    state.rows.clear();
  });

  for (const tab of $('tabs').querySelectorAll('.tab')) {
    tab.addEventListener('click', () => switchView(tab.dataset.view));
  }

  for (const button of $('gpuMode').querySelectorAll('.seg')) {
    button.addEventListener('click', () => {
      state.gpuMode = button.dataset.mode;
      for (const other of $('gpuMode').querySelectorAll('.seg')) {
        other.classList.toggle('active', other === button);
      }
      updateHeader();
      persist();
    });
  }

  for (const button of $('cpuMode').querySelectorAll('.seg')) {
    button.addEventListener('click', () => {
      state.cpuMode = button.dataset.mode;
      for (const other of $('cpuMode').querySelectorAll('.seg')) {
        other.classList.toggle('active', other === button);
      }
      renderCpuHint();
      persist();
    });
  }

  // Personalizzazioni: ogni controllo cambia una preferenza e la salva.
  const bindGroups = (id, key) => {
    for (const button of $(id).querySelectorAll('.seg, .swatch')) {
      button.addEventListener('click', () => setPref(key, button.dataset.value));
    }
  };
  bindGroups('setTheme', 'theme');
  bindGroups('setAccent', 'accent');
  bindGroups('setDensity', 'density');
  bindGroups('setRestore', 'restoreMode');
  bindGroups('setOverwrite', 'overwrite');

  $('setGlow').addEventListener('change', (event) => setPref('glow', event.target.checked));
  $('setMotion').addEventListener('change', (event) => setPref('motion', event.target.checked));
  $('setAutoOpen').addEventListener('change', (event) =>
    setPref('autoOpenOutput', event.target.checked),
  );
  $('setConfirm').addEventListener('change', (event) =>
    setPref('confirmClear', event.target.checked),
  );
  $('setOnTop').addEventListener('change', (event) =>
    setPref('alwaysOnTop', event.target.checked),
  );

  $('setTemplate').addEventListener('change', (event) => {
    if (event.target.value === 'custom') {
      $('setTemplateCustom').hidden = false;
      $('setTemplateCustom').focus();
      return;
    }
    setPref('nameTemplate', event.target.value);
  });
  $('setTemplateCustom').addEventListener('change', (event) => {
    const value = event.target.value.trim();
    if (!value) {
      syncSettings();
      return;
    }
    setPref('nameTemplate', value.includes('{name}') ? value : `{name}-${value}`);
  });

  $('btnRestoreDiscard').addEventListener('click', discardRestore);
  $('btnRestorePaused').addEventListener('click', () => applyRestore(false));
  $('btnRestoreResume').addEventListener('click', () => applyRestore(true));

  // Native drag & drop: Tauri hands over the real paths.
  try {
    const webview = tauri.webview && tauri.webview.getCurrentWebview();
    if (!webview) return;
    const drop = $('drop');
    webview.onDragDropEvent((event) => {
      const payload = event.payload || {};
      if (payload.type === 'enter' || payload.type === 'over') {
        drop.classList.add('over');
      } else if (payload.type === 'drop') {
        drop.classList.remove('over');
        addPaths(payload.paths || []);
      } else {
        drop.classList.remove('over');
      }
    });
  } catch {
    /* drag & drop unavailable: the buttons still work */
  }
}

function applyModes() {
  for (const other of $('gpuMode').querySelectorAll('.seg')) {
    other.classList.toggle('active', other.dataset.mode === state.gpuMode);
  }
  for (const other of $('cpuMode').querySelectorAll('.seg')) {
    other.classList.toggle('active', other.dataset.mode === state.cpuMode);
  }
  renderCpuHint();
}

/* ---------- session ---------- */

/// Coda salvata: l'app la propone e l'utente decide. Il file interrotto
/// riparte sempre dalla prima frame, così non esiste un video a metà.
function pendingFacts(pending) {
  const facts = [`${pending.items} files · ${formatBytes(pending.bytes)}`];
  if (pending.done > 0) facts.push(`${pending.done} already compressed and kept`);
  if (pending.missing > 0) facts.push(`${pending.missing} source files are no longer on disk`);
  if (pending.interrupted) {
    facts.push(
      `"${splitRel(pending.interrupted).base}" was interrupted: it starts over from the first frame`,
    );
  }
  if (pending.savedAt) {
    const when = new Date(pending.savedAt);
    facts.push(
      `Saved ${when.toLocaleDateString()} at ${when.toLocaleTimeString([], {
        hour: '2-digit',
        minute: '2-digit',
      })}`,
    );
  }
  return facts;
}

function handlePending(pending) {
  state.pending = pending || null;
  if (!state.pending) return;

  const mode = state.prefs.restoreMode;
  if (mode === 'never') {
    invoke('discard_session').catch(() => {});
    return;
  }
  if (mode === 'auto') {
    applyRestore(true);
    return;
  }

  $('restoreTitle').textContent = state.pending.crashed
    ? 'The last session was interrupted'
    : 'Restore the previous queue?';
  $('restoreText').textContent = state.pending.crashed
    ? 'The app closed while it was compressing. The interrupted file starts over from the beginning, so no video is ever left broken.'
    : 'The queue of the last session is still saved. Bring it back?';
  const list = $('restoreList');
  list.textContent = '';
  for (const fact of pendingFacts(state.pending)) {
    const row = document.createElement('li');
    row.textContent = fact;
    list.append(row);
  }
  $('restoreModal').hidden = false;
}

async function applyRestore(resume) {
  $('restoreModal').hidden = true;
  const pending = state.pending;
  state.pending = null;
  try {
    const recovery = await invoke('restore_session', { resume });
    const parts = [`${recovery.items} files`];
    if (recovery.done) parts.push(`${recovery.done} done`);
    if (recovery.skipped) parts.push(`${recovery.skipped} missing`);
    toast(`Queue restored · ${parts.join(' · ')}`, 7000);
    if (resume) switchView('queue');
  } catch (error) {
    state.pending = pending;
    toast(String(error));
  }
}

async function discardRestore() {
  $('restoreModal').hidden = true;
  state.pending = null;
  try {
    await invoke('discard_session');
    toast('Previous queue discarded');
  } catch (error) {
    toast(String(error));
  }
}

/// Conferma in-app: window.confirm non è affidabile nel webview.
function askConfirm(title, text, okLabel = 'Continue') {
  return new Promise((resolve) => {
    const modal = $('confirmModal');
    const ok = $('btnConfirmOk');
    const cancel = $('btnConfirmCancel');
    $('confirmTitle').textContent = title;
    $('confirmText').textContent = text;
    ok.textContent = okLabel;
    modal.hidden = false;
    const close = (value) => {
      modal.hidden = true;
      ok.removeEventListener('click', onOk);
      cancel.removeEventListener('click', onCancel);
      resolve(value);
    };
    const onOk = () => close(true);
    const onCancel = () => close(false);
    ok.addEventListener('click', onOk);
    cancel.addEventListener('click', onCancel);
  });
}

async function init() {
  if (!invoke) {
    toast('Tauri bridge unavailable: reopen the app', 10000);
    return;
  }
  wireEvents();
  buildAdvanced();
  switchView('encode');
  try {
    const info = await invoke('init_app');
    state.presets = info.presets || [];
    state.presetId = info.presetId || info.defaultPreset;
    state.outputDir = info.outputDir || '';
    state.cores = info.cores || 4;
    state.custom = info.custom || {};
    state.cpuMode = info.cpuMode || 'balanced';
    state.gpuMode = info.gpuMode || 'force';
    state.prefs = { ...state.prefs, ...(info.prefs || {}) };
    applyPrefs();
    syncSettings();
    $('outputDir').value = state.outputDir;
    state.version = info.version || '';
    $('versionChip').textContent = `v${info.version}`;
    $('updateVersion').textContent = `v${info.version}`;
    if (!info.ffmpeg) {
      $('engineChip').textContent = 'FFmpeg missing';
      toast('FFmpeg not found: put it in resources/ or on the PATH', 6000);
    }
    renderPresets();
    applyModes();
    renderGpu(info.hardware || []);
    syncAdvanced();
    applyState(info.queue);
    handlePending(info.pending);

    // Precarica la scheda Info mentre l'utente è ancora sulla schermata
    // Compress: al primo click i dati ci sono già.
    setTimeout(() => refreshInfo(), 500);

    // Controllo aggiornamenti silenzioso: niente rete finché la finestra non
    // è pronta, e niente installazione senza un click.
    $('updateVersion').textContent = `v${state.version}`;
    setTimeout(() => checkUpdates(false), 3500);

    if (listen) {
      listen('queue:update', (event) => applyState(event.payload));
      listen('import:progress', (event) => applyImportProgress(event.payload));
      listen('hardware:ready', (event) => renderGpu(event.payload));
      listen('dep:progress', (event) => applyDepProgress(event.payload));
      listen('update:progress', (event) => applyUpdateProgress(event.payload));
    }
  } catch (error) {
    toast(`Startup failed: ${error}`, 6000);
  }
}

init();
