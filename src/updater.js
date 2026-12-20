// Автообновление: проверка при запуске и диалог «Обновить лаунчер?».
import { reactive } from 'vue';
import { listen } from '@tauri-apps/api/event';
import { api, beginOperation, canStartOperation, endOperation, state } from './api.js';
import { stripMinecraftFormatting } from './minecraftText.js';

const SKIP_KEY = 'xd-update-skip';
const AUTO_KEY = 'xd-update-autocheck';

export const updater = reactive({
  info: null,
  open: false,
  checking: false,
  installing: false,
  done: 0,
  total: 0,
  error: '',
  autoCheck: localStorage.getItem(AUTO_KEY) !== '0',
});

export function setAutoCheck(value) {
  updater.autoCheck = !!value;
  try { localStorage.setItem(AUTO_KEY, value ? '1' : '0'); } catch { /* ignore */ }
}

let progressListener = null;
async function ensureListener() {
  if (progressListener) return;
  progressListener = await listen('update-progress', (e) => {
    updater.done = Number(e.payload?.done) || 0;
    updater.total = Number(e.payload?.total) || 0;
  }).catch(() => null);
}

/** silent: тихая проверка при запуске — диалог только если есть новая, не пропущенная версия. */
export async function checkForUpdate({ silent = false } = {}) {
  if (updater.checking || updater.installing) return updater.info;
  updater.checking = true;
  try {
    const info = await api.checkUpdate();
    updater.info = info;
    if (info?.available) {
      const skipped = localStorage.getItem(SKIP_KEY) === info.version;
      if (!silent || !skipped) { updater.error = ''; updater.open = true; }
    }
    return info;
  } catch (e) {
    if (!silent) updater.error = stripMinecraftFormatting(String(e));
    return null;
  } finally {
    updater.checking = false;
  }
}

let startupScheduled = false;
export function startupCheck() {
  if (!updater.autoCheck || startupScheduled) return;
  startupScheduled = true;
  setTimeout(() => checkForUpdate({ silent: true }), 2500);
}

export function later() { updater.open = false; }

export function skipVersion() {
  if (updater.info?.version) { try { localStorage.setItem(SKIP_KEY, updater.info.version); } catch { /* ignore */ } }
  updater.open = false;
}

export async function installUpdate() {
  if (updater.installing) return;
  if (!canStartOperation('update')) { updater.error = 'Сначала дождись окончания текущей операции или закрой игру.'; return; }
  updater.error = '';
  updater.installing = true;
  updater.done = 0;
  updater.total = updater.info?.size || 0;
  beginOperation('update');
  try {
    await ensureListener();
    await api.installUpdate();
    // Дальше лаунчер закроется сам, а установщик запустит новую версию.
  } catch (e) {
    updater.error = stripMinecraftFormatting(String(e).replace(/^.*Error\b[:\s]*/, ''));
    updater.installing = false;
    endOperation('update');
  }
}

export function openDownloadPage() {
  api.openUrl('https://xdlaunch.fun/#download').catch(() => {});
}
