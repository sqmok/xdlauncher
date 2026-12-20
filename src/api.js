import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { reactive } from 'vue';
import { stripMinecraftFormatting } from './minecraftText.js';

const inv = globalThis.__TAURI__?.core?.invoke ?? invoke;
const listenerFlags = { log: false, progress: false, focus: false };
let lastValidCustomFontData = '';
let initPromise = null;
let registerListenersPromise = null;
let pendingLogs = [];
let logFlushTimer = 0;
let pendingProgress = null;
let progressFlushTimer = 0;
let avatarTimer = 0;
let releaseTimer = 0;

function logLimit() { return state.config?.dev_low_memory ? 150 : 500; }
export function trimLogs() {
  const limit = logLimit();
  if (state.logs.length > limit) state.logs.splice(0, state.logs.length - limit);
}
function flushLogs() {
  logFlushTimer = 0;
  if (!pendingLogs.length) return;
  state.logs.push(...pendingLogs);
  pendingLogs = [];
  trimLogs();
}
export function clearLogs() {
  pendingLogs = [];
  if (logFlushTimer) clearTimeout(logFlushTimer);
  logFlushTimer = 0;
  state.logs.splice(0, state.logs.length);
}
function queueLog(line) {
  pendingLogs.push(line);
  if (pendingLogs.length >= 50) {
    if (logFlushTimer) clearTimeout(logFlushTimer);
    flushLogs();
    return;
  }
  if (!logFlushTimer) logFlushTimer = setTimeout(flushLogs, state.config?.dev_anti_freeze ? 120 : 16);
}
function flushProgress() {
  progressFlushTimer = 0;
  if (!pendingProgress) return;
  state.progress = pendingProgress;
  pendingProgress = null;
}
function queueProgress(payload) {
  pendingProgress = {
    value: Number(payload?.value ?? -1),
    maximum: Number(payload?.maximum ?? -1),
    status: stripMinecraftFormatting(payload?.status || ''),
  };
  if (!state.config?.dev_anti_freeze) {
    if (progressFlushTimer) clearTimeout(progressFlushTimer);
    progressFlushTimer = 0;
    flushProgress();
    return;
  }
  if (!progressFlushTimer) progressFlushTimer = setTimeout(flushProgress, 100);
}

export const state = reactive({
  config: null,
  instances: [],
  installedVersions: [],
  releaseVersions: [],
  ramMb: 8192,
  launcherVersion: '',
  logs: [],
  progress: { value: -1, maximum: -1, status: '' },
  busy: false,
  runningInstanceId: '',
  avatarCacheBust: 0,
  error: '',
  bootError: '',
  loading: true,
  showCreateInstance: false,
  requestedTab: '',
  instancePageOpen: false,
});

export const customizationDefaults = {
  theme: 'varim', accent: '#1bd96a', accent_2: '#1bd96a', background: '#16181c', bg_color_2: '#262a31', panel_color: '#262a31', text_color: '#ffffff', muted_color: '#96a2b0', danger_color: '#ff496e', success_color: '#1bd96a',
  background_mode: 'solid', background_image: '', background_fit: 'cover', background_dim: 0, background_blur: 0, gradient_angle: 150, grid_opacity: 0, glow_strength: 0,
  font_family: 'unbounded', heading_font: 'unbounded', custom_font_name: '', custom_font_data: '', custom_font_selection_migrated: false, ui_scale: 100, heading_scale: 100, letter_spacing: 0, uppercase_headings: false, outline_headings: false,
  corner_radius: 12, border_width: 1, card_opacity: 100, blur_amount: 0, shadow_strength: 10, card_style: 'solid', button_style: 'solid',
  sidebar_position: 'left', menu_style: 'full', compact_mode: false, show_account_card: true, show_footer: true, show_titlebar_subtitle: false, show_version_pill: true,
  animations_enabled: true, animation_speed: 100, liquid_speed: 100, menu_size: 100, custom_name: 'xd launcher', custom_subtitle: 'Minecraft launcher',
  hero_title: 'Твой Minecraft — в один клик', hero_subtitle: 'Версии, загрузчики, моды и аккаунты в одном месте. Выбери сборку — лаунчер сам всё скачает, подготовит Java и запустит игру.',
  developer_mode: false, custom_css: '', custom_css_enabled: false, dev_show_fps: false, dev_vsync: false, dev_anti_freeze: true, dev_low_memory: true, dev_verbose_logs: false, dev_confirm_close: false, discord_rpc: true,
};

const LEGACY_MIGRATION_KEY = 'xd-legacy-palette-migrated-v1';
function legacyMigrationDone() {
  try { return localStorage.getItem(LEGACY_MIGRATION_KEY) === '1'; } catch { return false; }
}
function markLegacyMigrationDone() {
  try { localStorage.setItem(LEGACY_MIGRATION_KEY, '1'); } catch { /* ignore */ }
}
function asBool(value, fallback) {
  if (typeof value === 'boolean') return value;
  if (value === 'true' || value === 1) return true;
  if (value === 'false' || value === 0) return false;
  return fallback;
}
function asString(value, fallback = '') { return typeof value === 'string' ? value : fallback; }
function asPositiveNumber(value, fallback) {
  const n = Number(value);
  return Number.isFinite(n) && n > 0 ? n : fallback;
}

export function normalizeConfig(raw) {
  const source = raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {};
  const config = { ...customizationDefaults, ...source };
  if (typeof config.theme !== 'string' || !config.theme || config.theme === 'dark') config.theme = 'varim';
  const colorKeys = ['accent', 'accent_2', 'background', 'bg_color_2', 'panel_color', 'text_color', 'muted_color', 'danger_color', 'success_color'];
  const legacyPalette = ['#ff4d00', '#ff7a33', '#140f0c', '#2a160d', '#201511', '#f5ecdc', '#cdb69e', '#ff5a3c', '#ffb347'];
  const isLegacyPalette = colorKeys.every((key, index) => String(config[key] || '').toLowerCase() === legacyPalette[index]);
  if (isLegacyPalette && !legacyMigrationDone()) {
    for (const key of colorKeys) config[key] = customizationDefaults[key];
    config.background_mode = 'solid';
    config.grid_opacity = 0;
    config.glow_strength = 0;
    config.heading_font = 'unbounded';
    config.uppercase_headings = false;
    config.outline_headings = false;
    config.corner_radius = 12;
    config.card_opacity = 100;
    config.shadow_strength = 10;
    config.show_titlebar_subtitle = false;
  }
  // Флаг ставится и для не-legacy конфига: если пользователь позже сам выберет
  // пресет «Варим с утра», повторной миграции уже не будет.
  markLegacyMigrationDone();
  for (const key of colorKeys) if (!/^#[0-9a-f]{6}$/i.test(config[key] || '')) config[key] = customizationDefaults[key];
  for (const key of ['custom_name', 'custom_subtitle', 'hero_title', 'hero_subtitle']) {
    if (!String(config[key] || '').trim()) config[key] = customizationDefaults[key];
    config[key] = stripMinecraftFormatting(config[key]);
  }
  const ranges = { menu_size: [10, 200], background_dim: [0, 90], background_blur: [0, 30], gradient_angle: [0, 360], grid_opacity: [0, 100], glow_strength: [0, 100], ui_scale: [50, 150], heading_scale: [50, 180], letter_spacing: [-2, 12], corner_radius: [0, 32], border_width: [0, 4], card_opacity: [0, 100], blur_amount: [0, 30], shadow_strength: [0, 100], animation_speed: [10, 300], liquid_speed: [10, 200] };
  for (const [key, [min, max]] of Object.entries(ranges)) {
    const value = Number(config[key]);
    config[key] = Number.isFinite(value) ? Math.min(max, Math.max(min, value)) : customizationDefaults[key];
  }
  const enums = {
    background_mode: ['solid', 'gradient', 'image'],
    background_fit: ['cover', 'contain', 'auto'],
    font_family: ['unbounded', 'segoe', 'arial', 'verdana', 'georgia', 'consolas', 'comic', 'custom'],
    heading_font: ['unbounded', 'arial-black', 'segoe', 'impact', 'georgia', 'consolas', 'verdana', 'custom'],
    card_style: ['solid', 'glass', 'flat', 'outline'],
    button_style: ['solid', 'outline', 'ghost'],
    sidebar_position: ['left', 'right'],
    menu_style: ['full', 'icons', 'text'],
    mirror: ['eu', 'ru'],
    gpu: ['default', 'discrete', 'integrated'],
    last_loader: ['vanilla', 'fabric', 'forge', 'neoforge', 'optifine'],
  };
  for (const [key, allowed] of Object.entries(enums)) {
    if (!allowed.includes(config[key])) config[key] = customizationDefaults[key] ?? allowed[0];
  }
  const boolKeys = ['uppercase_headings', 'outline_headings', 'compact_mode', 'show_account_card', 'show_footer', 'show_titlebar_subtitle', 'show_version_pill', 'animations_enabled', 'developer_mode', 'custom_css_enabled', 'dev_show_fps', 'dev_vsync', 'dev_anti_freeze', 'dev_low_memory', 'dev_verbose_logs', 'dev_confirm_close', 'discord_rpc', 'custom_font_selection_migrated', 'optimized', 'console', 'java_auto'];
  for (const key of boolKeys) config[key] = asBool(config[key], customizationDefaults[key] ?? false);
  for (const key of ['background_image', 'custom_css', 'java_path', 'java_args', 'wrapper', 'last_version']) config[key] = asString(config[key]);
  config.ram = asPositiveNumber(config.ram, 4096);
  config.resolution_w = Math.round(asPositiveNumber(config.resolution_w, 925));
  config.resolution_h = Math.round(asPositiveNumber(config.resolution_h, 350));
  if (typeof config.custom_font_name !== 'string') config.custom_font_name = '';
  // Не гоняем regex по многомегабайтной строке шрифта при каждом ответе backend:
  // та же самая строка уже была проверена.
  const fontDataValid = typeof config.custom_font_data === 'string'
    && config.custom_font_data.length <= 11200000
    && (!config.custom_font_data || config.custom_font_data === lastValidCustomFontData
      || /^data:font\/(?:ttf|otf|woff2?);base64,[A-Za-z0-9+/=]+$/.test(config.custom_font_data));
  if (!fontDataValid) {
    config.custom_font_name = '';
    config.custom_font_data = '';
  } else if (config.custom_font_data) {
    lastValidCustomFontData = config.custom_font_data;
  }
  if (!config.custom_font_data) {
    if (config.font_family === 'custom') config.font_family = 'unbounded';
    if (config.heading_font === 'custom') config.heading_font = 'unbounded';
    config.custom_font_selection_migrated = true;
  } else if (!config.custom_font_selection_migrated) {
    // Раньше загруженный свой шрифт всегда перекрывал оба списка шрифтов.
    // Один раз честно показываем его выбранным: после этого встроенный
    // шрифт можно выбрать в списке, и он действительно применится.
    config.font_family = 'custom';
    config.heading_font = 'custom';
    config.custom_font_selection_migrated = true;
  }
  if (!Array.isArray(config.accounts)) config.accounts = [];
  config.accounts = config.accounts
    .filter((account) => account && typeof account === 'object' && !Array.isArray(account))
    .map((account) => ({
      ...account,
      username: stripMinecraftFormatting(asString(account.username)),
      type: asString(account.type, 'offline') || 'offline',
      avatar_url: account?.type === 'xdaccount' && typeof account.avatar_url === 'string' && /^https:\/\/xdlaunch\.fun\/avatars\/[^?#]+$/.test(account.avatar_url) ? account.avatar_url : '',
    }))
    .filter((account) => account.username);
  const selected = Math.trunc(Number(config.selected_account));
  config.selected_account = config.accounts.length && Number.isFinite(selected)
    ? Math.min(Math.max(selected, 0), config.accounts.length - 1)
    : 0;
  config.selected_instance = typeof config.selected_instance === 'string' ? config.selected_instance.trim() : '';
  return config;
}

export function normalizeInstance(instance) {
  if (!instance || typeof instance !== 'object' || Array.isArray(instance)) return null;
  const numberOrZero = (value) => {
    const n = Number(value);
    return Number.isFinite(n) && n > 0 ? n : 0;
  };
  return {
    ...instance,
    id: asString(instance.id),
    name: stripMinecraftFormatting(asString(instance.name, 'Инстанс')) || 'Инстанс',
    mc_version: asString(instance.mc_version),
    loader: ['vanilla', 'fabric', 'forge', 'neoforge', 'optifine'].includes(instance.loader) ? instance.loader : 'vanilla',
    loader_version: asString(instance.loader_version),
    group: stripMinecraftFormatting(asString(instance.group)),
    notes: stripMinecraftFormatting(asString(instance.notes)),
    icon: asString(instance.icon, 'grass-block') || 'grass-block',
    account_username: asString(instance.account_username),
    ram_mb: numberOrZero(instance.ram_mb),
    resolution_w: numberOrZero(instance.resolution_w),
    resolution_h: numberOrZero(instance.resolution_h),
    server_address: asString(instance.server_address),
    java_path: asString(instance.java_path),
    java_args: asString(instance.java_args),
    pre_launch_command: asString(instance.pre_launch_command),
    post_exit_command: asString(instance.post_exit_command),
    fps_boost: instance.fps_boost === true,
    fps_boost_skipped: Array.isArray(instance.fps_boost_skipped) ? instance.fps_boost_skipped.filter((slug) => typeof slug === 'string') : [],
    created_at: numberOrZero(instance.created_at),
    last_played_at: numberOrZero(instance.last_played_at),
    playtime_seconds: numberOrZero(instance.playtime_seconds),
  };
}

// Конфиг плоский, кроме accounts: поверхностная копия не дублирует огромную
// строку custom_font_data (строки неизменяемы, достаточно ссылки на неё).
function cloneConfig(value) {
  if (!value || typeof value !== 'object') return value ?? null;
  return {
    ...value,
    accounts: Array.isArray(value.accounts) ? value.accounts.map((account) => ({ ...account })) : value.accounts,
  };
}
// Поля, которые backend меняет отдельными командами (вход/удаление аккаунта,
// выбор инстанса). Полный snapshot настроек не должен их откатывать, поэтому
// в момент фактической записи подмешиваем актуальные значения из state.
const VOLATILE_CONFIG_KEYS = ['accounts', 'selected_account', 'selected_instance', 'last_version', 'last_loader'];
let lastSavedConfig = null;
let pendingSavedConfig = null;
let saveQueue = Promise.resolve();
// Растёт, когда backend прислал новый конфиг: точечный patch volatile-поля,
// поставленный в очередь до этого, мог устареть (например, индекс аккаунта).
let volatileGeneration = 0;

function currentVolatileConfig() {
  const volatile = {};
  for (const key of VOLATILE_CONFIG_KEYS) {
    if (state.config && key in state.config) {
      volatile[key] = key === 'accounts' && Array.isArray(state.config.accounts)
        ? state.config.accounts.map((account) => ({ ...account }))
        : state.config[key];
    }
  }
  return volatile;
}

export function markConfigSaved(config) {
  lastSavedConfig = cloneConfig(config);
  pendingSavedConfig = lastSavedConfig;
}
export function applyConfigResponse(raw) {
  const incoming = normalizeConfig(raw);
  const savedBaseline = cloneConfig(incoming);
  volatileGeneration += 1;
  // Если в очереди есть несохранённые правки настроек, ответ backend
  // (например, после входа в аккаунт) не должен стирать их из UI: поверх
  // присланного конфига возвращаем поля, отличающиеся от последнего сохранённого.
  const hasPendingEdits = pendingSavedConfig && lastSavedConfig && pendingSavedConfig !== lastSavedConfig;
  if (hasPendingEdits) {
    for (const key of Object.keys(pendingSavedConfig)) {
      if (VOLATILE_CONFIG_KEYS.includes(key)) continue;
      if (pendingSavedConfig[key] !== lastSavedConfig[key]) incoming[key] = pendingSavedConfig[key];
    }
  }
  state.config = incoming;
  lastSavedConfig = savedBaseline;
  if (!hasPendingEdits) pendingSavedConfig = savedBaseline;
  trimLogs();
  return state.config;
}
function enqueueSave(snapshot, refresh = false, explicitPatch = null) {
  const queued = cloneConfig(snapshot);
  const generationAtQueue = volatileGeneration;
  pendingSavedConfig = queued;
  let effective = null;
  const task = saveQueue.then(async () => {
    // Актуальные volatile-поля берём непосредственно перед save_config:
    // пока сохранение ждало очереди, аккаунты/выбор могли измениться.
    const patch = explicitPatch ? { ...explicitPatch } : {};
    if (generationAtQueue !== volatileGeneration) {
      for (const key of VOLATILE_CONFIG_KEYS) delete patch[key];
    }
    effective = { ...queued, ...currentVolatileConfig(), ...patch };
    if (pendingSavedConfig === queued) pendingSavedConfig = effective;
    await inv('save_config', { config: effective });
    lastSavedConfig = effective;
    if (refresh) await refreshLauncherState();
  });
  saveQueue = task.catch(() => {
    if (pendingSavedConfig === queued || pendingSavedConfig === effective) {
      pendingSavedConfig = lastSavedConfig;
    }
  });
  return task;
}
export function queueSaveConfig({ refresh = false } = {}) {
  return enqueueSave(state.config, refresh);
}
export function saveConfigPatch(patch) {
  const base = cloneConfig(pendingSavedConfig || lastSavedConfig || state.config || {});
  return enqueueSave({ ...base, ...patch }, false, patch);
}

export async function refreshLauncherState() {
  const boot = await inv('get_bootstrap') || {};
  applyConfigResponse(boot.config);
  state.instances = (Array.isArray(boot.instances) ? boot.instances : []).map(normalizeInstance).filter(Boolean);
  state.installedVersions = (Array.isArray(boot.installedVersions) ? boot.installedVersions : [])
    .filter((version) => typeof version === 'string' && version.trim())
    .map((version) => stripMinecraftFormatting(version));
  state.ramMb = asPositiveNumber(boot.ramMb, 8192);
  state.launcherVersion = stripMinecraftFormatting(asString(boot.launcherVersion)).replace(/^v(?=\d)/i, '');
  return boot;
}

let avatarRefreshInFlight = false;
let lastAvatarRefresh = 0;

export async function refreshAccountAvatars(force = false) {
  if (avatarRefreshInFlight || !state.config?.accounts?.some((a) => a.type === 'xdaccount')) return;
  const now = Date.now();
  if (!force && now - lastAvatarRefresh < 30000) return;
  avatarRefreshInFlight = true;
  lastAvatarRefresh = now;
  try {
    const cfg = await inv('refresh_account_avatars');
    if (!state.config || !Array.isArray(cfg?.accounts)) return;
    for (const fresh of cfg.accounts) {
      const current = state.config.accounts.find((a) => a.type === fresh.type && a.username === fresh.username);
      const avatarUrl = fresh.type === 'xdaccount' && typeof fresh.avatar_url === 'string' && /^https:\/\/xdlaunch\.fun\/avatars\/[^?#]+$/.test(fresh.avatar_url) ? fresh.avatar_url : '';
      if (current && current.avatar_url !== avatarUrl) current.avatar_url = avatarUrl;
    }
    if (force) state.avatarCacheBust += 1;
  } catch {
    // Не блокируем повтор на полные 30 секунд после сетевой ошибки.
    lastAvatarRefresh = Date.now() - 25000;
  } finally {
    avatarRefreshInFlight = false;
  }
}

function registerListeners() {
  // Параллельные вызовы ждут одну и ту же регистрацию: иначе оба увидят
  // listenerFlags=false и повесят дубли слушателей log/progress.
  if (registerListenersPromise) return registerListenersPromise;
  registerListenersPromise = (async () => {
    const failures = [];
    if (!listenerFlags.log) {
      try { await listen('log', (e) => queueLog(stripMinecraftFormatting(e.payload?.line))); listenerFlags.log = true; }
      catch (e) { failures.push(e); }
    }
    if (!listenerFlags.progress) {
      try { await listen('progress', (e) => queueProgress(e.payload)); listenerFlags.progress = true; }
      catch (e) { failures.push(e); }
    }
    if (!listenerFlags.focus) {
      window.addEventListener('focus', () => { void refreshAccountAvatars(); });
      listenerFlags.focus = true;
    }
    if (failures.length) throw failures[0];
  })().finally(() => { registerListenersPromise = null; });
  return registerListenersPromise;
}

export function init() {
  if (initPromise) return initPromise;
  initPromise = (async () => {
    state.loading = true;
    try {
      await refreshLauncherState();
      state.bootError = '';
      await registerListeners();
      clearTimeout(avatarTimer);
      clearTimeout(releaseTimer);
      avatarTimer = setTimeout(() => { void refreshAccountAvatars(); }, 3000);
      releaseTimer = setTimeout(getReleaseVersions, 4000);
    } catch (e) {
      const message = stripMinecraftFormatting(String(e));
      if (!state.config) state.bootError = message;
      else state.error = message;
    } finally {
      state.loading = false;
    }
  })().finally(() => { initPromise = null; });
  return initPromise;
}

export async function getReleaseVersions() {
  try {
    const versions = await inv('get_release_versions');
    state.releaseVersions = (Array.isArray(versions) ? versions : [])
      .filter((version) => typeof version === 'string' && version.trim())
      .map((version) => stripMinecraftFormatting(version));
  } catch { state.releaseVersions = []; }
}

export async function saveConfig() {
  await queueSaveConfig({ refresh: true });
}

// Общий счётчик операций: state.busy означает «идёт хотя бы одна операция».
// Запуск, обновление и удаление учитывают чужие операции, а параллельные
// установки не блокируют друг друга без необходимости.
const operationCounts = {};
function syncBusy() {
  state.busy = Object.values(operationCounts).some((count) => count > 0);
}
export function beginOperation(kind = 'general') {
  operationCounts[kind] = (operationCounts[kind] || 0) + 1;
  syncBusy();
}
export function endOperation(kind = 'general') {
  operationCounts[kind] = Math.max(0, (operationCounts[kind] || 0) - 1);
  syncBusy();
}
export function hasOperation(...kinds) {
  return kinds.some((kind) => (operationCounts[kind] || 0) > 0);
}
export function canStartOperation(kind) {
  if (kind === 'launch' || kind === 'update') return !state.busy;
  if (kind === 'delete') return !hasOperation('install', 'create', 'delete', 'update', 'general');
  if (kind === 'install' || kind === 'create' || kind === 'account') return !hasOperation('delete', 'update');
  return true;
}

// Per-instance lock: мутации менеджера инстанса не должны пересекаться с
// установкой/удалением/обновлением/запуском того же инстанса (и друг с другом),
// но операции над разными инстансами друг друга не блокируют. Чтения
// (лог, файл, список) разрешены, пока инстанс не удаляется.
const READ_ONLY_INSTANCE_OPS = new Set(['read', 'read-file', 'log', 'logs', 'files', 'folder', 'open-entry']);
const instanceOperationCounts = new Map();
export function hasInstanceOperation(instanceId, ...kinds) {
  const counts = instanceOperationCounts.get(instanceId);
  if (!counts) return false;
  if (!kinds.length) return [...counts.values()].some((count) => count > 0);
  return kinds.some((kind) => (counts.get(kind) || 0) > 0);
}
export function canStartInstanceOperation(instanceId, kind) {
  if (!instanceId) return true;
  const counts = instanceOperationCounts.get(instanceId);
  if (!counts) return true;
  const active = [...counts.entries()].filter(([, count]) => count > 0).map(([activeKind]) => activeKind);
  if (!active.length) return true;
  if (READ_ONLY_INSTANCE_OPS.has(kind)) return !active.includes('delete');
  return active.every((activeKind) => READ_ONLY_INSTANCE_OPS.has(activeKind));
}
export function beginInstanceOperation(instanceId, kind) {
  if (!instanceId) return;
  if (!instanceOperationCounts.has(instanceId)) instanceOperationCounts.set(instanceId, new Map());
  const counts = instanceOperationCounts.get(instanceId);
  counts.set(kind, (counts.get(kind) || 0) + 1);
}
export function endInstanceOperation(instanceId, kind) {
  const counts = instanceOperationCounts.get(instanceId);
  if (!counts) return;
  counts.set(kind, Math.max(0, (counts.get(kind) || 0) - 1));
  if (![...counts.values()].some((count) => count > 0)) instanceOperationCounts.delete(instanceId);
}
export function setBusy(on) {
  if (on) beginOperation('general');
  else endOperation('general');
}

export async function launch(version, loader, instanceId = state.config?.selected_instance || '', quickPlay = null) {
  if (!canStartOperation('launch') || !canStartInstanceOperation(instanceId, 'launch')) {
    state.error = 'Дождись окончания текущей операции, затем запусти игру ещё раз.';
    return false;
  }
  beginOperation('launch');
  beginInstanceOperation(instanceId, 'launch');
  state.runningInstanceId = instanceId || '';
  state.error = '';
  try {
    const r = await inv('launch_game', { request: { version, loader, instance_id: instanceId || null, quick_play_kind: quickPlay?.kind || null, quick_play_value: quickPlay?.value || null } });
    if (String(r).startsWith('exited:')) state.error = 'Игра завершилась вскоре после запуска — смотрите лог.';
    return true;
  } catch (e) {
    state.error = stripMinecraftFormatting(String(e));
    return false;
  } finally {
    state.runningInstanceId = '';
    endInstanceOperation(instanceId, 'launch');
    endOperation('launch');
  }
}

function cleanInstance(value) {
  if (Array.isArray(value)) return value.map(normalizeInstance).filter(Boolean);
  return normalizeInstance(value);
}

export const api = {
  invoke: inv,
  listInstances: async () => cleanInstance(await inv('list_instances')),
  createInstance: async (request) => cleanInstance(await inv('create_instance', { request })),
  updateInstance: async (instance) => cleanInstance(await inv('update_instance', { instance })),
  setFpsBoost: async (instanceId, on) => {
    const result = await inv('set_fps_boost', { instanceId, on });
    return { ...result, instance: cleanInstance(result.instance) };
  },
  duplicateInstance: async (id, name) => cleanInstance(await inv('duplicate_instance', { id, name })),
  deleteInstance: async (id) => cleanInstance(await inv('delete_instance', { id })),
  selectInstance: (id) => inv('select_instance', { id }),
  instanceContent: (id) => inv('get_instance_content', { id }),
  toggleInstanceContent: (id, kind, filename, enabled) => inv('toggle_instance_content', { id, kind, filename, enabled }),
  deleteInstanceContent: (id, kind, filename) => inv('delete_instance_content', { id, kind, filename }),
  openInstanceFolder: (id, kind) => inv('open_instance_folder', { id, kind }),
  exportInstance: (id) => inv('export_instance', { id }),
  importInstance: async (path) => cleanInstance(await inv('import_instance', { path })),
  importInstanceFile: async (filename, dataBase64) => cleanInstance(await inv('import_instance_file', { filename, dataBase64 })),
  getLoaderVersions: (loader, mcVersion) => inv('get_loader_versions', { loader, mcVersion }),
  listInstanceFiles: (id, path) => inv('list_instance_files', { id, path }),
  readInstanceFile: (id, path) => inv('read_instance_file', { id, path }),
  writeInstanceFile: (id, path, content) => inv('write_instance_file', { id, path, content }),
  createInstanceEntry: (id, path, isDir) => inv('create_instance_entry', { id, path, isDir }),
  renameInstanceEntry: (id, path, newName) => inv('rename_instance_entry', { id, path, newName }),
  deleteInstanceEntry: (id, path) => inv('delete_instance_entry', { id, path }),
  duplicateInstanceEntry: (id, path) => inv('duplicate_instance_entry', { id, path }),
  uploadInstanceFile: (id, path, filename, dataBase64) => inv('upload_instance_file', { id, path, filename, dataBase64 }),
  openInstanceEntry: (id, path) => inv('open_instance_entry', { id, path }),
  listInstanceLogs: (id) => inv('list_instance_logs', { id }),
  readInstanceLog: (id, path) => inv('read_instance_log', { id, path }),
  deleteInstanceLog: (id, path) => inv('delete_instance_log', { id, path }),
  listInstanceServers: (id) => inv('list_instance_servers', { id }),
  saveInstanceServer: (id, index, name, address) => inv('save_instance_server', { id, index, name, address }),
  deleteInstanceServer: (id, index) => inv('delete_instance_server', { id, index }),
  addOffline: (u) => inv('add_offline_account', { username: u }),
  loginElyby: (u, p) => inv('login_elyby', { username: u, password: p }),
  loginXd: (u, p) => inv('login_xdaccount', { username: u, password: p }),
  registerXd: (u, p) => inv('register_xdaccount', { username: u, password: p }),
  loginMicrosoft: () => inv('login_microsoft'),
  removeAccount: (i) => inv('remove_account', { index: i }),
  refreshAccountAvatars: () => refreshAccountAvatars(true),
  modrinthSearch: (q, t, v, l) => inv('modrinth_search', { query: q, projectType: t, version: v, loader: l }),
  modrinthInstall: (id, v, l, instanceId) => inv('modrinth_install', { projectId: id, version: v, loader: l, instanceId: instanceId || null }),
  modrinthBrowse: (query, filters, index, offset, limit) => inv('modrinth_browse', { query, filters, index, offset, limit }),
  modrinthTags: (kind) => inv('modrinth_tags', { kind }),
  modrinthProject: (id) => inv('modrinth_project', { id }),
  modrinthProjectVersions: (id, loaders = [], gameVersions = []) => inv('modrinth_project_versions', { id, loaders, gameVersions }),
  modrinthInstallVersion: (versionId, instanceId, world) => inv('modrinth_install_version', { versionId, instanceId, world: world || null }),
  modrinthInstallModpack: async (versionId, icon) => cleanInstance(await inv('modrinth_install_modpack', { versionId, icon: icon || null })),
  modrinthInstallModpackFile: async (filename, dataBase64, icon) => cleanInstance(await inv('modrinth_install_modpack_file', { filename, dataBase64, icon: icon || null })),
  modrinthInstalled: (instanceId) => inv('modrinth_installed', { instanceId }),
  sourceBrowse: (source, projectType, query, page, perPage, sort, gameVersion, loader) => inv('source_browse', { source, projectType, query, page, perPage, sort, gameVersion, loader }),
  sourceProject: (source, projectType, id) => inv('source_project', { source, projectType, id }),
  sourceProjectVersions: (source, projectType, id, loaders = [], gameVersions = []) => inv('source_project_versions', { source, projectType, id, loaders, gameVersions }),
  sourceInstallVersion: (source, projectType, projectId, version, title, instanceId, world) => inv('source_install_version', { source, projectType, projectId, version, title, instanceId, world: world || null }),
  sourceInstallModpack: async (source, projectId, version, title, icon) => cleanInstance(await inv('source_install_modpack', { source, projectId, version, title, icon: icon || null })),
  openUrl: (url) => inv('open_url', { url }),
  xdMods: (q, token) => inv('xd_mods', { query: q, token: token ?? null }),
  xdDownloadMod: (id, instanceId) => inv('xd_download_mod', { id, instanceId: instanceId || null }),
  gallery: (kind) => inv('gallery', { kind }),
  profile: (token, user) => inv('profile', { token: token ?? null, user: user ?? null }),
  checkUpdate: () => inv('check_update'),
  installUpdate: () => inv('install_update'),
  openFolder: (p) => inv('open_folder', { path: p ?? null }),
};
