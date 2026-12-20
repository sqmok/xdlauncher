<script setup>
import { computed, ref } from 'vue';
import { state, api, init, customizationDefaults, normalizeConfig, queueSaveConfig, clearLogs as clearLauncherLogs, trimLogs } from '../api.js';
import { stripMinecraftFormatting } from '../minecraftText.js';

const message = ref('');
const error = ref('');
const logFilter = ref('');
const importText = ref('');
const showDiagnostics = ref(false);

const folders = [
  { id: '@config', label: 'Папка .xdlauncher' },
  { id: '@versions', label: 'Versions' },
  { id: '@mods', label: 'Mods' },
  { id: '@logs', label: 'Logs' },
  { id: '@runtime', label: 'Runtime / Java' },
  { id: '@instances', label: 'Instances' },
  { id: '@exports', label: 'Exports' },
];

function cloneConfig(value) {
  if (!value || typeof value !== 'object') return {};
  return { ...value, accounts: Array.isArray(value.accounts) ? value.accounts.map((account) => ({ ...account })) : value.accounts };
}
// Экспорт только по allowlist: аккаунты, токены, пути/аргументы Java, wrapper,
// custom CSS и данные шрифта в файл не попадают в принципе.
const EXPORT_KEYS = [
  ...Object.keys(customizationDefaults).filter((key) => !['custom_css', 'custom_font_name', 'custom_font_data'].includes(key)),
  'ram', 'optimized', 'console', 'java_auto', 'resolution_w', 'resolution_h', 'mirror', 'gpu',
];
// Импорт дополнительно не включает developer mode, dev-флаги и custom CSS:
// их можно включить только вручную в интерфейсе.
const IMPORT_KEYS = EXPORT_KEYS.filter((key) => key !== 'developer_mode' && key !== 'custom_css_enabled' && !key.startsWith('dev_'));
const IMPORT_DEFAULTS = { ...customizationDefaults, ram: 4096, optimized: true, console: false, java_auto: true, resolution_w: 925, resolution_h: 350, mirror: 'eu', gpu: 'default' };
const sanitizedConfig = computed(() => {
  const source = state.config || {};
  const config = {};
  for (const key of EXPORT_KEYS) {
    if (!(key in source)) continue;
    const value = source[key];
    config[key] = typeof value === 'string' && value.length > 1000 ? `/* длинное значение не экспортируется: ${value.length} символов */` : value;
  }
  if (source.custom_css) config.custom_css = `/* custom CSS не экспортируется: ${String(source.custom_css).length} символов */`;
  return config;
});
let lastSavedConfig = cloneConfig(state.config || {});
const snapshot = computed(() => ({
  launcherVersion: state.launcherVersion,
  launcherChannel: 'stable',
  config: sanitizedConfig.value,
  installedVersions: state.installedVersions,
  instancesCount: state.instances.length,
  selectedInstance: state.config?.selected_instance || '',
  releaseVersionsCount: state.releaseVersions.length,
  ramMb: state.ramMb,
  busy: state.busy,
  progress: state.progress,
  error: state.error,
  logsCount: state.logs.length,
}));
const diagnostics = computed(() => JSON.stringify({
  generatedAt: new Date().toISOString(),
  userAgent: navigator.userAgent,
  language: navigator.language,
  online: navigator.onLine,
  window: { width: window.innerWidth, height: window.innerHeight, devicePixelRatio: window.devicePixelRatio },
  ...snapshot.value,
}, null, 2));
const filteredLogs = computed(() => {
  const query = logFilter.value.trim().toLowerCase();
  return query ? state.logs.filter((line) => line.toLowerCase().includes(query)) : state.logs;
});
const displayedLogs = computed(() => filteredLogs.value.slice(-2000));

async function copyText(text, label) {
  error.value = '';
  try { await navigator.clipboard.writeText(text); message.value = `${label} скопировано.`; }
  catch {
    const area = document.createElement('textarea');
    area.value = text; document.body.appendChild(area); area.select();
    document.execCommand('copy'); area.remove();
    message.value = `${label} скопировано.`;
  }
}
async function saveDev(text = 'Настройки разработчика сохранены.') {
  error.value = '';
  try {
    await queueSaveConfig();
    lastSavedConfig = cloneConfig(state.config);
    message.value = text;
    return true;
  } catch (e) {
    Object.assign(state.config, cloneConfig(lastSavedConfig));
    error.value = stripMinecraftFormatting(String(e));
    return false;
  }
}
async function refreshBootstrap() {
  if (state.busy) { error.value = 'Дождись окончания текущей операции, затем перечитывай конфиг.'; return; }
  error.value = '';
  await init();
  if (!state.bootError) lastSavedConfig = cloneConfig(state.config || {});
  message.value = state.bootError ? '' : 'Конфиг и состояние перечитаны с диска.';
  if (state.bootError) error.value = state.bootError;
}
function clearLogs() { clearLauncherLogs(); message.value = 'Лог очищен.'; }
function addTestLog() { state.logs.push(`[dev] тестовая запись ${new Date().toLocaleTimeString()}`); trimLogs(); message.value = 'Тестовая запись добавлена в лог.'; }
function testProgress() { state.progress = { value: 50, maximum: 100, status: 'dev: тест прогресса' }; message.value = 'Тестовый прогресс установлен в нижней строке.'; }
function resetProgress() { state.progress = { value: -1, maximum: -1, status: 'готов' }; state.error = ''; message.value = 'Статус и ошибка сброшены.'; }
async function openFolder(id) {
  error.value = '';
  try { await api.openFolder(id); } catch (e) { error.value = String(e); }
}
function exportConfig() {
  const blob = new Blob([JSON.stringify(sanitizedConfig.value, null, 2)], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url; link.download = 'xdlauncher-config-sanitized.json'; link.click();
  URL.revokeObjectURL(url);
  message.value = 'Экспорт конфига по allowlist без аккаунтов и секретов запущен. Если скачивание не началось, используй копирование JSON.';
}
async function importConfig() {
  error.value = '';
  try {
    const parsed = JSON.parse(importText.value);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error('нужен JSON-объект конфига');
    const patch = {};
    let skipped = 0;
    for (const [key, value] of Object.entries(parsed)) {
      if (!IMPORT_KEYS.includes(key)) { skipped += 1; continue; }
      const expected = typeof IMPORT_DEFAULTS[key];
      const valid = expected === 'number'
        ? typeof value === 'number' && Number.isFinite(value)
        : expected === 'boolean'
          ? typeof value === 'boolean'
          : typeof value === 'string' && value.length <= 10000;
      if (!valid) { skipped += 1; continue; }
      patch[key] = value;
    }
    if (!Object.keys(patch).length) throw new Error('в JSON нет допустимых настроек для импорта');
    const current = cloneConfig(state.config);
    const preserved = {};
    for (const key of ['accounts', 'selected_account', 'selected_instance', 'last_version', 'last_loader', 'developer_mode', 'custom_css', 'custom_css_enabled', 'custom_font_name', 'custom_font_data', 'java_path', 'java_args', 'wrapper']) preserved[key] = current[key];
    for (const key of Object.keys(current)) if (key.startsWith('dev_')) preserved[key] = current[key];
    state.config = normalizeConfig({ ...current, ...patch, ...preserved });
    const saved = await saveDev(`Конфиг импортирован. Аккаунты, developer mode, dev-флаги и custom CSS не перезаписывались${skipped ? `; пропущено полей: ${skipped}` : ''}.`);
    if (saved) importText.value = '';
  } catch (e) { error.value = `Импорт не удался: ${stripMinecraftFormatting(String(e))}`; }
}
async function resetCustomization() {
  const preserved = {};
  for (const key of ['developer_mode', 'custom_css', 'custom_css_enabled', 'dev_show_fps', 'dev_vsync', 'dev_anti_freeze', 'dev_low_memory', 'dev_verbose_logs', 'dev_confirm_close']) preserved[key] = state.config[key];
  Object.assign(state.config, customizationDefaults, preserved);
  await saveDev('Кастомизация сброшена, dev-настройки и custom CSS сохранены.');
}
async function resetSettings() {
  const keep = { accounts: state.config.accounts, selected_account: state.config.selected_account, last_version: state.config.last_version, last_loader: state.config.last_loader, selected_instance: state.config.selected_instance, developer_mode: true };
  Object.assign(state.config, customizationDefaults, { ram: 4096, java_auto: true, java_path: '', java_args: '', optimized: true, console: false, wrapper: '', resolution_w: 925, resolution_h: 350, mirror: 'eu', gpu: 'default' }, keep);
  await saveDev('Настройки сброшены. Аккаунты, выбранная версия и режим разработчика сохранены.');
}
function reloadUi() { window.location.reload(); }
</script>

<template>
  <section class='card dev-toggle-card'>
    <div class='section-head'><div><div class='section-kicker'>Developer mode</div><h2>Панель разработчика</h2><p class='card-subtitle'>Токены аккаунтов здесь не показываются и не экспортируются.</p></div><span class='pill'>DEV</span></div>
    <div class='dev-grid'>
      <div class='stat-card'><span>Версия лаунчера</span><strong>{{ state.launcherVersion || '—' }} · Релиз</strong></div>
      <div class='stat-card'><span>Установлено версий</span><strong>{{ state.installedVersions.length }}</strong></div>
      <div class='stat-card'><span>Аккаунтов</span><strong>{{ state.config.accounts.length }}</strong></div>
      <div class='stat-card'><span>RAM системы</span><strong>{{ Math.round(state.ramMb / 1024) }} ГБ</strong></div>
      <div class='stat-card'><span>Выбрано</span><strong>{{ state.config.last_version || '—' }} · {{ state.config.last_loader }}</strong></div>
      <div class='stat-card'><span>Состояние</span><strong>{{ state.busy ? 'busy' : 'idle' }}</strong></div>
    </div>
    <p class='ok-text' v-if='message'>{{ stripMinecraftFormatting(message) }}</p>
    <p class='error-text' v-if='error'>{{ stripMinecraftFormatting(error) }}</p>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Инструменты</div><h2>Быстрые действия</h2></div></div>
    <div class='actions-row' style='margin-top: 0'>
      <button class='btn' type='button' @click='refreshBootstrap'>Перечитать конфиг с диска</button>
      <button class='btn secondary' type='button' @click='reloadUi'>Перезагрузить интерфейс</button>
      <button class='btn secondary' type='button' @click='addTestLog'>Тестовая запись в лог</button>
      <button class='btn secondary' type='button' @click='testProgress'>Тест прогресса</button>
      <button class='btn secondary' type='button' @click='resetProgress'>Сбросить статус</button>
      <button class='btn secondary' type='button' @click="copyText(diagnostics, 'Диагностика')">Копировать диагностику</button>
    </div>
    <p class='muted' style='margin-top: 12px'>Перечитывание конфига сбросит несохранённые изменения интерфейса.</p>
    <div class='actions-row'><button class='btn secondary' type='button' v-for='folder in folders' :key='folder.id' @click='openFolder(folder.id)'>{{ folder.label }}</button></div>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Флаги</div><h2>Dev-настройки</h2></div></div>
    <div class='toggle-list'>
      <label class='switch toggle-row'><input type='checkbox' v-model='state.config.dev_show_fps' />FPS и состояние поверх интерфейса; счётчик обновляется через requestAnimationFrame</label>
      <label class='switch toggle-row'><input type='checkbox' v-model='state.config.dev_vsync' />Ограничивать декоративные анимации интерфейса (не настоящий VSync и не влияет на игру)</label>
      <label class='switch toggle-row'><input type='checkbox' v-model='state.config.dev_anti_freeze' />Режим против фризов интерфейса — пакетные обновления лога и прогресса, меньше blur и бесконечных анимаций</label>
      <label class='switch toggle-row'><input type='checkbox' v-model='state.config.dev_low_memory' />Экономный режим интерфейса — короткий лог, меньше blur и анимаций; лог обрезается сразу при включении в настройках</label>
      <label class='switch toggle-row'><input type='checkbox' v-model='state.config.dev_verbose_logs' />Подробные dev-логи</label>
      <label class='switch toggle-row'><input type='checkbox' v-model='state.config.dev_confirm_close' />Подтверждать закрытие лаунчера</label>
      <label class='switch toggle-row'><input type='checkbox' v-model='state.config.custom_css_enabled' />Включить custom CSS</label>
    </div>
    <label class='field' style='margin-top: 14px'>Custom CSS<textarea class='code-area' v-model='state.config.custom_css' spellcheck='false' placeholder='.card { border-color: red; }'></textarea></label>
    <div class='actions-row'><button class='btn' type='button' @click='saveDev()'>Сохранить dev-настройки</button></div>
  </section>

  <section class='card'>
    <div class='log-head'><div class='log-title'><span class='window-dots'><span></span><span></span><span></span></span><h2>Лог лаунчера</h2></div><span class='count-pill'>{{ filteredLogs.length }} / {{ state.logs.length }}</span></div>
    <div class='search-bar'><label class='field grow'>Фильтр лога<input type='text' v-model='logFilter' placeholder='error, java, natives...' /></label><button class='btn secondary' type='button' @click="copyText(filteredLogs.join('\n'), logFilter.trim() ? 'Отфильтрованный лог' : 'Лог')">{{ logFilter.trim() ? 'Копировать отфильтрованный лог' : 'Копировать' }}</button><button class='btn danger' type='button' @click='clearLogs'>Очистить</button></div>
    <p class='card-subtitle' v-if='filteredLogs.length > displayedLogs.length'>Показаны последние {{ displayedLogs.length }} из {{ filteredLogs.length }} строк.</p><pre class='log-panel' style='margin-top: 14px'>{{ displayedLogs.length ? displayedLogs.join('\n') : 'Лог пуст или фильтр ничего не нашёл.' }}</pre>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Config</div><h2>Импорт и экспорт</h2><p class='card-subtitle'>Экспорт идёт по allowlist без аккаунтов и секретов. Импорт проверяет типы и не трогает аккаунты, developer mode, dev-флаги и custom CSS.</p></div></div>
    <div class='actions-row' style='margin-top: 0'>
      <button class='btn' type='button' @click='exportConfig'>Скачать конфиг JSON</button>
      <button class='btn secondary' type='button' @click="copyText(JSON.stringify(sanitizedConfig, null, 2), 'Конфиг')">Копировать конфиг</button>
      <button class='btn secondary' type='button' @click='resetCustomization'>Сбросить кастомизацию</button>
      <button class='btn danger' type='button' @click='resetSettings'>Сбросить все настройки</button>
    </div>
    <label class='field' style='margin-top: 14px'>Импорт JSON<textarea class='code-area' v-model='importText' spellcheck='false' placeholder='Вставь JSON конфига сюда'></textarea></label>
    <div class='actions-row'><button class='btn' type='button' :disabled='!importText.trim()' @click='importConfig'>Импортировать конфиг</button></div>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Inspector</div><h2>Состояние приложения</h2></div><button class='btn secondary' type='button' @click='showDiagnostics = !showDiagnostics'>{{ showDiagnostics ? 'Показать snapshot' : 'Показать диагностику' }}</button></div>
    <pre class='log-panel json-panel'>{{ stripMinecraftFormatting(showDiagnostics ? diagnostics : JSON.stringify(snapshot, null, 2)) }}</pre>
  </section>
</template>
