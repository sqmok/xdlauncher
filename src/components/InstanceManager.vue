<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { state, api, beginInstanceOperation, beginOperation, canStartInstanceOperation, canStartOperation, clearLogs, endInstanceOperation, endOperation } from '../api.js';
import { confirmDialog, promptDialog } from '../dialog.js';
import InstanceIcon from './InstanceIcon.vue';
import InstanceIconPicker from './InstanceIconPicker.vue';
import XdSelect from './XdSelect.vue';
import XdCombobox from './XdCombobox.vue';
import { useLiquidIndicator } from '../liquidIndicator.js';
import { stripMinecraftFormatting } from '../minecraftText.js';

const props = defineProps({
  instance: { type: Object, required: true },
  versions: { type: Array, default: () => [] },
  groups: { type: Array, default: () => [] },
  accounts: { type: Array, default: () => [] },
  launching: { type: Boolean, default: false },
});
const emit = defineEmits(['close', 'play', 'updated', 'deleted', 'duplicated', 'imported', 'exported', 'open-catalog']);
// Backend пока принимает файлы только целиком в base64, поэтому без потокового
// контракта ограничиваем размер вместо чтения любого файла целиком в память.
const MAX_BASE64_FILE_BYTES = 64 * 1024 * 1024;
const MAX_BASE64_TOTAL_BYTES = 128 * 1024 * 1024;
const MAX_UPLOAD_FILES = 100;
const MAX_EDITOR_CHARS = 2 * 1024 * 1024;
const MAX_LOG_CHARS = 2 * 1024 * 1024;
const MAX_DISPLAYED_ROWS = 500;
const MAX_DISPLAYED_LOG_LINES = 2000;
const READ_ONLY_MANAGER_OPS = new Set(['read', 'read-file', 'log', 'logs', 'files', 'folder', 'open-entry']);

const loaderOptions = [
  { value: 'vanilla', label: 'Vanilla' },
  { value: 'fabric', label: 'Fabric' },
  { value: 'forge', label: 'Forge' },
  { value: 'neoforge', label: 'NeoForge' },
  { value: 'optifine', label: 'OptiFine' },
];
const contentKinds = [
  { id: 'mods', label: 'Моды', folder: 'mods', letter: 'M' },
  { id: 'resourcepacks', label: 'Ресурспаки', folder: 'resourcepacks', letter: 'R' },
  { id: 'shaderpacks', label: 'Шейдеры', folder: 'shaderpacks', letter: 'S' },
];
const tabs = [
  { id: 'content', label: 'Content' },
  { id: 'files', label: 'Files' },
  { id: 'worlds', label: 'Worlds' },
  { id: 'logs', label: 'Logs' },
  { id: 'share', label: 'Share' },
];

const activeTab = ref('content');
const managerTabsRef = ref(null);
const { indicatorRef: managerIndicatorRef, indicatorStyle: managerIndicatorStyle } = useLiquidIndicator(managerTabsRef, activeTab);
const busy = ref('');
const message = ref('');
const error = ref('');
const menuOpen = ref(false);
const settingsOpen = ref(false);
const draft = ref(clone(props.instance));
const editorModalRef = ref(null);
const settingsModalRef = ref(null);
let previouslyFocused = null;
let loadSeq = 0;
let logSeq = 0;
let editorSeq = 0;
let settingsSeq = 0;

const content = ref({ mods: [], resourcepacks: [], shaderpacks: [], worlds: [] });
const contentSearch = ref('');
const contentFilter = ref('all');
const contentSort = ref('name');
const contentUpload = ref(null);

const filesPath = ref('');
const files = ref([]);
const fileSearch = ref('');
const fileUpload = ref(null);
const editor = ref(null);
const editorContent = ref('');

const worldSearch = ref('');
const servers = ref([]);
const serverFormOpen = ref(false);
const serverForm = ref({ index: null, name: '', address: '', originalName: '', originalAddress: '' });

const logs = ref([]);
const selectedLog = ref('live');
const logContent = ref('');
const logSearch = ref('');
const logLoading = ref(false);
const logError = ref('');
const logTruncated = ref(false);

const exportPath = ref('');
const importPath = ref('');

function clone(value) { return value ? JSON.parse(JSON.stringify(value)) : null; }
function loaderLabel(value) { return loaderOptions.find((o) => o.value === value)?.label || value || 'Vanilla'; }
function formatDate(seconds) {
  const value = Number(seconds);
  if (!Number.isFinite(value) || value <= 0) return '—';
  const date = new Date(value * 1000);
  if (Number.isNaN(date.getTime())) return '—';
  return date.toLocaleString('ru-RU', { day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' });
}
function formatPlaytime(seconds) {
  const value = Number(seconds);
  if (!Number.isFinite(value) || value <= 0) return '0 мин';
  const hours = Math.floor(value / 3600);
  const minutes = Math.floor((value % 3600) / 60);
  return hours ? `${hours} ч ${minutes} мин` : `${minutes} мин`;
}
function formatSize(bytes) {
  const size = Number(bytes);
  if (!Number.isFinite(size) || size <= 0) return '0 Б';
  const units = ['Б', 'КБ', 'МБ', 'ГБ'];
  let value = size;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) { value /= 1024; unit += 1; }
  return `${value >= 10 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
}
async function run(label, fn, success = '', kind = 'general') {
  const instanceId = props.instance.id;
  if (busy.value) {
    error.value = 'Дождись окончания текущей операции, затем попробуй ещё раз.';
    return null;
  }
  if (!canStartOperation(kind) || !canStartInstanceOperation(instanceId, label) || (state.runningInstanceId === instanceId && !READ_ONLY_MANAGER_OPS.has(label))) {
    error.value = 'Дождись окончания текущей операции, затем попробуй ещё раз.';
    return null;
  }
  beginOperation(kind);
  beginInstanceOperation(instanceId, label);
  busy.value = label;
  error.value = '';
  message.value = '';
  try {
    const result = await fn();
    if (success) message.value = stripMinecraftFormatting(success);
    return result;
  } catch (e) {
    error.value = stripMinecraftFormatting(String(e));
    return null;
  } finally {
    busy.value = '';
    endInstanceOperation(instanceId, label);
    endOperation(kind);
  }
}
async function copyText(text, success) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const area = document.createElement('textarea');
    area.value = text;
    document.body.appendChild(area);
    area.select();
    document.execCommand('copy');
    area.remove();
  }
  message.value = stripMinecraftFormatting(success);
}
function validateBase64Files(selected) {
  if (selected.length > MAX_UPLOAD_FILES) {
    error.value = `Слишком много файлов за один раз: максимум ${MAX_UPLOAD_FILES}. Раздели загрузку на несколько частей.`;
    return false;
  }
  const tooBig = selected.find((file) => file.size > MAX_BASE64_FILE_BYTES);
  if (tooBig) {
    error.value = `Файл «${stripMinecraftFormatting(tooBig.name)}» больше 64 МБ. Пока backend принимает файлы только целиком в base64, такие файлы безопасно передать нельзя.`;
    return false;
  }
  const total = selected.reduce((sum, file) => sum + file.size, 0);
  if (total > MAX_BASE64_TOTAL_BYTES) {
    error.value = 'Суммарный размер файлов больше 128 МБ. Пока backend принимает файлы только целиком в base64, раздели загрузку на несколько частей.';
    return false;
  }
  return true;
}
async function fileToBase64(file) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const parts = [];
  for (let i = 0; i < bytes.length; i += 32768) {
    parts.push(String.fromCharCode(...bytes.subarray(i, i + 32768)));
    if (i > 0 && i % (4 * 1024 * 1024) === 0) await new Promise((resolve) => setTimeout(resolve, 0));
  }
  return btoa(parts.join(''));
}

const allContent = computed(() => contentKinds.flatMap((kind) => (content.value[kind.id] || []).map((item) => ({ ...item, kind: kind.id, kindLabel: kind.label, letter: kind.letter }))));
const filteredContent = computed(() => {
  const q = contentSearch.value.trim().toLowerCase();
  const list = allContent.value.filter((item) => {
    if (contentFilter.value !== 'all' && item.kind !== contentFilter.value) return false;
    return !q || `${item.name || ''} ${item.filename || ''} ${item.kindLabel || ''}`.toLowerCase().includes(q);
  });
  return [...list].sort((a, b) => {
    if (contentSort.value === 'date') return (Number(b.modified_at) || 0) - (Number(a.modified_at) || 0);
    if (contentSort.value === 'size') return (Number(b.size_bytes) || 0) - (Number(a.size_bytes) || 0);
    return String(a.name || '').toLowerCase().localeCompare(String(b.name || '').toLowerCase(), 'ru');
  });
});
const contentCount = computed(() => allContent.value.length);
const displayedContent = computed(() => filteredContent.value.slice(0, MAX_DISPLAYED_ROWS));
const filteredFiles = computed(() => {
  const q = fileSearch.value.trim().toLowerCase();
  return files.value.filter((file) => !q || String(file.name || '').toLowerCase().includes(q));
});
const displayedFiles = computed(() => filteredFiles.value.slice(0, MAX_DISPLAYED_ROWS));
const fileBreadcrumbs = computed(() => {
  const parts = filesPath.value ? filesPath.value.split('/') : [];
  return parts.map((name, index) => ({ name, path: parts.slice(0, index + 1).join('/') }));
});
const filteredWorlds = computed(() => {
  const q = worldSearch.value.trim().toLowerCase();
  return (content.value.worlds || []).filter((world) => !q || String(world.name || '').toLowerCase().includes(q));
});
const filteredServers = computed(() => {
  const q = worldSearch.value.trim().toLowerCase();
  return servers.value.map((server, index) => ({ ...server, index })).filter((server) => !q || `${server.name || ''} ${server.address || ''}`.toLowerCase().includes(q));
});
const displayedWorlds = computed(() => filteredWorlds.value.slice(0, MAX_DISPLAYED_ROWS));
const displayedServers = computed(() => filteredServers.value.slice(0, MAX_DISPLAYED_ROWS));
const quickWorldSupported = computed(() => {
  const parts = String(props.instance.mc_version || '').split(/\D+/).filter(Boolean).map(Number);
  return parts[0] === 1 && (parts[1] || 0) >= 20;
});
const allLogLines = computed(() => (selectedLog.value === 'live' ? state.logs : logContent.value.split(/\r?\n/)));
const filteredLogLines = computed(() => {
  const q = logSearch.value.trim().toLowerCase();
  return q ? allLogLines.value.filter((line) => line.toLowerCase().includes(q)) : allLogLines.value;
});
const displayedLogLines = computed(() => filteredLogLines.value.slice(-MAX_DISPLAYED_LOG_LINES).map((line) => stripMinecraftFormatting(line)));
const logIsPartial = computed(() => !!logSearch.value.trim() || filteredLogLines.value.length > displayedLogLines.value.length);
const selectedLogMeta = computed(() => logs.value.find((log) => log.path === selectedLog.value) || null);
const contentFilterOptions = computed(() => [{ value: 'all', label: 'Весь контент' }, ...contentKinds.map((kind) => ({ value: kind.id, label: `${kind.label} · ${content.value[kind.id].length}` }))]);
const contentSortOptions = [
  { value: 'name', label: 'По названию' },
  { value: 'date', label: 'Сначала новые' },
  { value: 'size', label: 'По размеру' },
];
const logOptions = computed(() => [{ value: 'live', label: 'Живой лог лаунчера' }, ...logs.value.map((log) => ({ value: log.path, label: `${log.name} · ${formatSize(log.size_bytes)}` }))]);
// Backend хранит только account_username, поэтому тип аккаунта с одинаковым
// ником восстановить после перезапуска нельзя. В рамках сессии различаем
// аккаунты значением type+username+index, а в backend отправляем только ник.
const accountOptions = computed(() => {
  const usernameCounts = new Map();
  for (const account of props.accounts) usernameCounts.set(account.username, (usernameCounts.get(account.username) || 0) + 1);
  const options = [{ value: '', label: 'Глобальный выбранный' }, ...props.accounts.map((account, index) => ({
    value: `${account.type}\u001f${account.username}\u001f${index}`,
    label: `${account.username} · ${account.type}${usernameCounts.get(account.username) > 1 ? ` · #${index + 1}` : ''}`,
  }))];
  const username = draft.value?.account_username || '';
  const matches = props.accounts.filter((account) => account.username === username);
  if (username && !draft.value?.__account_type && matches.length !== 1) {
    options.push({ value: `__ambiguous__\u001f${username}`, label: `${username} · ${matches.length ? 'тип не сохранён, выбери аккаунт' : 'аккаунт не найден'}` });
  }
  return options;
});
const accountSelectValue = computed({
  get() {
    const username = draft.value?.account_username || '';
    if (!username) return '';
    const type = draft.value?.__account_type || '';
    const index = props.accounts.findIndex((account) => account.username === username && (!type || account.type === type));
    const matches = props.accounts.filter((account) => account.username === username);
    if (index >= 0 && (type || matches.length === 1)) return `${props.accounts[index].type}\u001f${username}\u001f${index}`;
    return `__ambiguous__\u001f${username}`;
  },
  set(value) {
    if (!draft.value) return;
    if (!value) { draft.value.account_username = ''; draft.value.__account_type = ''; return; }
    const [type, username] = String(value).split('\u001f');
    draft.value.account_username = username || '';
    draft.value.__account_type = type === '__ambiguous__' ? '' : type;
  },
});

function normalizeContent(raw) {
  const source = raw && typeof raw === 'object' ? raw : {};
  const normalized = {};
  for (const kind of ['mods', 'resourcepacks', 'shaderpacks', 'worlds']) {
    normalized[kind] = (Array.isArray(source[kind]) ? source[kind] : [])
      .filter((item) => item && typeof item === 'object')
      .map((item) => ({ ...item, name: stripMinecraftFormatting(item.name), filename: String(item.filename || '') }));
  }
  return normalized;
}
function normalizeServers(raw) {
  return (Array.isArray(raw) ? raw : [])
    .filter((server) => server && typeof server === 'object')
    .map((server) => ({ ...server, name: stripMinecraftFormatting(server.name), address: stripMinecraftFormatting(server.address), icon: typeof server.icon === 'string' && /^[A-Za-z0-9+/=]+$/.test(server.icon) ? server.icon : '' }));
}
async function loadContent(id = props.instance.id, seq = loadSeq) {
  const loaded = normalizeContent(await api.instanceContent(id));
  if (seq === loadSeq && id === props.instance.id) content.value = loaded;
}
async function loadFiles(path = filesPath.value, id = props.instance.id, seq = loadSeq) {
  const loaded = await api.listInstanceFiles(id, path);
  if (seq !== loadSeq || id !== props.instance.id) return;
  files.value = (Array.isArray(loaded) ? loaded : []).filter((file) => file && typeof file === 'object').map((file) => ({ ...file, name: String(file.name || ''), path: String(file.path || '') }));
  filesPath.value = path;
}
async function loadLogs(id = props.instance.id, seq = loadSeq) {
  const loaded = await api.listInstanceLogs(id);
  if (seq === loadSeq && id === props.instance.id) logs.value = (Array.isArray(loaded) ? loaded : []).filter((log) => log && typeof log === 'object');
}
async function loadServers(id = props.instance.id, seq = loadSeq) {
  const loaded = normalizeServers(await api.listInstanceServers(id));
  if (seq === loadSeq && id === props.instance.id) servers.value = loaded;
}
async function loadAll() {
  const id = props.instance.id;
  const seq = ++loadSeq;
  const results = await Promise.allSettled([loadContent(id, seq), loadFiles(filesPath.value, id, seq), loadLogs(id, seq), loadServers(id, seq)]);
  if (seq !== loadSeq || id !== props.instance.id) return;
  const failed = results.find((result) => result.status === 'rejected');
  if (failed) error.value = stripMinecraftFormatting(String(failed.reason));
}
watch(() => props.instance.id, async (id, oldId) => {
  if (id !== oldId) {
    editorSeq += 1;
    settingsSeq += 1;
    logSeq += 1;
    activeTab.value = 'content';
    filesPath.value = '';
    selectedLog.value = 'live';
    logContent.value = '';
    logLoading.value = false;
    logError.value = '';
    logTruncated.value = false;
    logSearch.value = '';
    exportPath.value = '';
    importPath.value = '';
    editor.value = null;
    settingsOpen.value = false;
    menuOpen.value = false;
    serverFormOpen.value = false;
    content.value = { mods: [], resourcepacks: [], shaderpacks: [], worlds: [] };
    files.value = [];
    logs.value = [];
    servers.value = [];
  }
  draft.value = clone(props.instance);
  await loadAll();
}, { immediate: true });
watch(() => props.instance, (instance) => { if (!settingsOpen.value) draft.value = clone(instance); }, { deep: true });

function play(quickPlay = null) { menuOpen.value = false; emit('play', quickPlay); }
function openSettings() {
  settingsSeq += 1;
  draft.value = clone(props.instance);
  const matches = props.accounts.filter((account) => account.username === draft.value.account_username);
  draft.value.__account_type = matches.length === 1 ? matches[0].type : '';
  settingsOpen.value = true;
  menuOpen.value = false;
}
function closeSettings() {
  settingsSeq += 1;
  draft.value = clone(props.instance);
  settingsOpen.value = false;
}
function closeEditor() { editorSeq += 1; editor.value = null; }
async function saveSettings() {
  const seq = settingsSeq;
  const instanceId = props.instance.id;
  const next = clone(draft.value);
  delete next.__account_type;
  next.name = String(next.name || '').trim();
  next.mc_version = String(next.mc_version || '').trim();
  if (!next.name) { error.value = 'Название инстанса не может быть пустым.'; return; }
  if (!next.mc_version) { error.value = 'Выбери версию Minecraft.'; return; }
  for (const [key, label, max] of [['ram_mb', 'RAM', 1048576], ['resolution_w', 'Ширина окна', 7680], ['resolution_h', 'Высота окна', 4320]]) {
    const value = Number(next[key] || 0);
    if (!Number.isInteger(value) || value < 0 || value > max) { error.value = `${label}: нужно целое число от 0 до ${max}.`; return; }
    next[key] = value;
  }
  let boostSkipped = [];
  const updated = await run('settings', async () => {
    const boostWasOn = !!props.instance.fps_boost;
    const boostWant = !!next.fps_boost;
    const targetChanged = next.mc_version !== props.instance.mc_version || next.loader !== props.instance.loader;
    // Смена версии или загрузчика при включённом бусте: сначала снять старый
    // набор, после сохранения поставить новый под новую цель.
    if (boostWasOn && targetChanged) await api.setFpsBoost(props.instance.id, false);
    let saved = await api.updateInstance(next);
    if (boostWant) {
      const result = await api.setFpsBoost(props.instance.id, true);
      saved = result.instance;
      boostSkipped = Array.isArray(result.skipped) ? result.skipped : [];
    } else if (boostWasOn && !targetChanged) {
      saved = (await api.setFpsBoost(props.instance.id, false)).instance;
    }
    return saved;
  }, 'Настройки инстанса сохранены.');
  if (updated && boostSkipped.length) {
    message.value = `Буст FPS включён, но под эту версию не нашлись моды: ${boostSkipped.join(', ')}.`;
  }
  if (updated) {
    emit('updated', updated);
    // Закрытая и заново открытая во время сохранения модалка не должна
    // закрываться повторно или терять новый draft.
    if (seq === settingsSeq && instanceId === props.instance.id && settingsOpen.value) {
      draft.value = clone(updated);
      settingsOpen.value = false;
    }
  }
}
async function openFolder(kind) { menuOpen.value = false; await run('folder', () => api.openInstanceFolder(props.instance.id, kind)); }
async function duplicateInstance() {
  menuOpen.value = false;
  const name = await promptDialog('Как назвать копию инстанса?', `${props.instance.name} копия`, { title: 'Копировать инстанс', confirmText: 'Создать копию' });
  if (name === null) return;
  const copy = await run('duplicate', () => api.duplicateInstance(props.instance.id, name), `Создана копия «${name}».`, 'create');
  if (copy) emit('duplicated', { copy, originalId: props.instance.id });
}
async function deleteInstance() {
  menuOpen.value = false;
  if (state.runningInstanceId === props.instance.id) { error.value = 'Нельзя удалить запущенный инстанс.'; return; }
  if (!(await confirmDialog(`Удалить инстанс «${props.instance.name}» вместе с его мирами, модами и настройками?`, { title: 'Удалить инстанс', confirmText: 'Удалить', danger: true }))) return;
  const remaining = await run('delete', () => api.deleteInstance(props.instance.id), '', 'delete');
  if (remaining) emit('deleted', remaining);
}
async function exportInstance() {
  menuOpen.value = false;
  const path = await run('export', () => api.exportInstance(props.instance.id), 'Экспорт инстанса готов.');
  if (path) { exportPath.value = path; emit('exported', path); }
}
async function importInstance() {
  if (!importPath.value.trim()) { error.value = 'Укажи путь к ZIP-файлу инстанса.'; return; }
  const imported = await run('import', () => api.importInstance(importPath.value.trim()), 'Инстанс импортирован.', 'create');
  if (imported) { importPath.value = ''; emit('imported', imported); }
}

async function toggleContent(item) {
  const updated = await run('content', () => api.toggleInstanceContent(props.instance.id, item.kind, item.filename, !item.enabled));
  if (updated) content.value = normalizeContent(updated);
}
async function deleteContent(item) {
  if (!(await confirmDialog(`Удалить «${item.name}» из инстанса?`, { title: 'Удалить файл', confirmText: 'Удалить', danger: true }))) return;
  const updated = await run('content', () => api.deleteInstanceContent(props.instance.id, item.kind, item.filename), `Удалено: ${item.name}`);
  if (updated) content.value = normalizeContent(updated);
}
async function uploadContent(event) {
  const selected = [...event.target.files];
  event.target.value = '';
  if (!selected.length || !validateBase64Files(selected)) return;
  const kind = contentKinds.find((item) => item.id === contentFilter.value) || contentKinds[0];
  await run('upload', async () => {
    for (const file of selected) await api.uploadInstanceFile(props.instance.id, kind.folder, file.name, await fileToBase64(file));
    await loadContent();
  }, `Добавлено в «${kind.label}»: ${selected.length}`);
}

async function navigateFiles(path) { await run('files', () => loadFiles(path)); }
async function openEntry(file) {
  if (file.is_dir) { await navigateFiles(file.path); return; }
  const seq = ++editorSeq;
  const instanceId = props.instance.id;
  const loaded = await run('read-file', () => api.readInstanceFile(instanceId, file.path));
  if (!loaded || seq !== editorSeq || instanceId !== props.instance.id) return;
  const content = String(loaded.content || '');
  if (content.length > MAX_EDITOR_CHARS) {
    error.value = 'Файл слишком большой для встроенного редактора (больше 2 МБ текста). Открой его во внешнем редакторе через папку инстанса.';
    return;
  }
  editor.value = loaded;
  editorContent.value = content;
}
async function saveEditor() {
  if (!editor.value) return;
  if (editorContent.value.length > MAX_EDITOR_CHARS) { error.value = 'Файл слишком большой для встроенного редактора (больше 2 МБ текста).'; return; }
  const seq = editorSeq;
  const instanceId = props.instance.id;
  const currentEditor = editor.value;
  const content = editorContent.value;
  const saved = await run('write-file', () => api.writeInstanceFile(instanceId, currentEditor.path, content), 'Файл сохранён.');
  if (!saved || instanceId !== props.instance.id) return;
  await loadFiles();
  if (seq === editorSeq && editor.value === currentEditor) {
    editor.value = saved;
    editorContent.value = String(saved.content || '');
  }
}
async function createEntry(isDir) {
  const name = await promptDialog(isDir ? 'Введите название новой папки' : 'Введите название нового файла', isDir ? 'новая-папка' : 'новый-файл.txt', { title: isDir ? 'Новая папка' : 'Новый файл', confirmText: 'Создать' });
  if (!name?.trim()) return;
  const path = filesPath.value ? `${filesPath.value}/${name.trim()}` : name.trim();
  await run('create-entry', async () => { await api.createInstanceEntry(props.instance.id, path, isDir); await loadFiles(); }, isDir ? 'Папка создана.' : 'Файл создан.');
}
async function renameEntry(file) {
  const name = await promptDialog('Введите новое название', file.name, { title: 'Переименовать', confirmText: 'Переименовать' });
  if (!name?.trim() || name.trim() === file.name) return;
  await run('rename-entry', async () => { await api.renameInstanceEntry(props.instance.id, file.path, name.trim()); await loadFiles(); }, 'Переименовано.');
}
async function duplicateEntry(file) {
  await run('duplicate-entry', async () => { await api.duplicateInstanceEntry(props.instance.id, file.path); await loadFiles(); }, 'Копия создана.');
}
async function deleteEntry(file) {
  if (!(await confirmDialog(`Удалить «${file.name}»${file.is_dir ? ' и всё внутри' : ''}?`, { title: 'Удалить файл', confirmText: 'Удалить', danger: true }))) return;
  await run('delete-entry', async () => { await api.deleteInstanceEntry(props.instance.id, file.path); await loadFiles(); }, `Удалено: ${file.name}`);
}
async function openEntryInExplorer(file) { await run('open-entry', () => api.openInstanceEntry(props.instance.id, file.path)); }
async function uploadFiles(event) {
  const selected = [...event.target.files];
  event.target.value = '';
  if (!selected.length || !validateBase64Files(selected)) return;
  await run('upload-files', async () => {
    for (const file of selected) await api.uploadInstanceFile(props.instance.id, filesPath.value, file.name, await fileToBase64(file));
    await loadFiles();
  }, `Загружено файлов: ${selected.length}`);
}

function startAddServer() { serverForm.value = { index: null, name: '', address: '', originalName: '', originalAddress: '' }; serverFormOpen.value = true; }
function startEditServer(server) { serverForm.value = { index: server.index, name: server.name, address: server.address, originalName: server.name, originalAddress: server.address }; serverFormOpen.value = true; }
function cancelServerForm() { serverFormOpen.value = false; serverForm.value = { index: null, name: '', address: '', originalName: '', originalAddress: '' }; }
function resolveServerIndex(form) {
  if (form.index === null) return null;
  const current = servers.value[form.index];
  if (current && current.name === form.originalName && current.address === form.originalAddress) return form.index;
  const found = servers.value.findIndex((server) => server.name === form.originalName && server.address === form.originalAddress);
  return found >= 0 ? found : -1;
}
async function saveServer() {
  const name = serverForm.value.name.trim();
  const address = serverForm.value.address.trim();
  if (!name || !address) { error.value = 'Укажи название и адрес сервера.'; return; }
  const index = resolveServerIndex(serverForm.value);
  if (index === -1) { error.value = 'Список серверов изменился. Обнови страницу инстанса и попробуй ещё раз.'; await loadServers().catch(() => {}); return; }
  const updated = await run('server', () => api.saveInstanceServer(props.instance.id, index, name, address), 'Сервер сохранён.');
  if (updated) { servers.value = normalizeServers(updated); cancelServerForm(); }
}
async function deleteServer(server) {
  if (!(await confirmDialog(`Удалить сервер «${server.name}» из списка?`, { title: 'Удалить сервер', confirmText: 'Удалить', danger: true }))) return;
  const index = resolveServerIndex({ index: server.index, originalName: server.name, originalAddress: server.address });
  if (index === -1) { error.value = 'Список серверов изменился. Обнови страницу инстанса и попробуй ещё раз.'; await loadServers().catch(() => {}); return; }
  const updated = await run('server', () => api.deleteInstanceServer(props.instance.id, index), 'Сервер удалён.');
  if (updated) servers.value = normalizeServers(updated);
}
async function deleteWorld(world) {
  if (!(await confirmDialog(`Удалить мир «${world.name}» навсегда?`, { title: 'Удалить мир', confirmText: 'Удалить', danger: true }))) return;
  const updated = await run('world', () => api.deleteInstanceContent(props.instance.id, 'worlds', world.filename), `Мир удалён: ${world.name}`);
  if (updated) content.value = normalizeContent(updated);
}

function setLogContent(content) {
  const text = String(content || '');
  logTruncated.value = text.length > MAX_LOG_CHARS;
  logContent.value = logTruncated.value ? text.slice(-MAX_LOG_CHARS) : text;
}
async function selectLog(path) {
  const seq = ++logSeq;
  const id = props.instance.id;
  selectedLog.value = path;
  logContent.value = '';
  logError.value = '';
  logTruncated.value = false;
  if (path === 'live') { logLoading.value = false; return; }
  if (busy.value) {
    logLoading.value = false;
    logError.value = 'Дождись окончания текущей операции и нажми «Обновить», чтобы загрузить этот лог.';
    return;
  }
  logLoading.value = true;
  const loaded = await run('log', () => api.readInstanceLog(id, path));
  if (seq !== logSeq || id !== props.instance.id || selectedLog.value !== path) return;
  logLoading.value = false;
  if (loaded) setLogContent(loaded.content);
  else logError.value = error.value || 'Не удалось загрузить лог.';
}
async function refreshLogs() {
  const seq = ++logSeq;
  const id = props.instance.id;
  const path = selectedLog.value;
  if (path !== 'live') { logContent.value = ''; logTruncated.value = false; }
  logError.value = '';
  logLoading.value = path !== 'live';
  const result = await run('logs', async () => {
    await loadLogs(id, loadSeq);
    if (path !== 'live') {
      const loaded = await api.readInstanceLog(id, path);
      if (seq === logSeq && id === props.instance.id && selectedLog.value === path) setLogContent(loaded.content);
    }
    return true;
  }, 'Логи обновлены.');
  if (seq === logSeq && id === props.instance.id && selectedLog.value === path) {
    logLoading.value = false;
    if (!result && path !== 'live') logError.value = error.value || 'Не удалось загрузить лог.';
  }
}
async function deleteLog() {
  const path = selectedLog.value;
  const id = props.instance.id;
  if (path === 'live') return;
  if (!(await confirmDialog(`Удалить лог «${selectedLogMeta.value?.name || path}»?`, { title: 'Удалить лог', confirmText: 'Удалить', danger: true }))) return;
  await run('delete-log', async () => {
    await api.deleteInstanceLog(id, path);
    if (id === props.instance.id && selectedLog.value === path) {
      logSeq += 1;
      selectedLog.value = 'live';
      logContent.value = '';
      logError.value = '';
      logTruncated.value = false;
    }
    await loadLogs(id, loadSeq);
  }, 'Лог удалён.');
}
function downloadLog() {
  const name = selectedLog.value === 'live' ? 'xdlauncher-live.log' : (selectedLogMeta.value?.name || 'instance.log');
  const url = URL.createObjectURL(new Blob([displayedLogLines.value.join('\n')], { type: 'text/plain;charset=utf-8' }));
  const link = document.createElement('a');
  link.href = url;
  link.download = name;
  link.click();
  URL.revokeObjectURL(url);
}
function focusModal(modal) {
  nextTick(() => modal.value?.querySelector('input:not(:disabled), textarea:not(:disabled), button:not(:disabled)')?.focus());
}
watch(editor, (value) => { if (value) { previouslyFocused = document.activeElement; focusModal(editorModalRef); } });
watch(settingsOpen, (value) => { if (value) { previouslyFocused = document.activeElement; focusModal(settingsModalRef); } });
function onManagerKeydown(event) {
  const modal = editor.value ? editorModalRef.value : settingsOpen.value ? settingsModalRef.value : null;
  if (event.key === 'Escape') {
    if (editor.value) { event.preventDefault(); closeEditor(); }
    else if (settingsOpen.value) { event.preventDefault(); closeSettings(); }
    else if (menuOpen.value) { event.preventDefault(); menuOpen.value = false; }
    else if (serverFormOpen.value) { event.preventDefault(); cancelServerForm(); }
    return;
  }
  if (event.key !== 'Tab' || !modal) return;
  const focusable = [...modal.querySelectorAll('button:not(:disabled), input:not(:disabled), textarea:not(:disabled), [href], [tabindex]:not([tabindex="-1"])')].filter((el) => el.offsetParent !== null);
  if (!focusable.length) return;
  const first = focusable[0];
  const last = focusable[focusable.length - 1];
  if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
  else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
}
onMounted(() => window.addEventListener('keydown', onManagerKeydown));
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onManagerKeydown);
  if (previouslyFocused?.isConnected) previouslyFocused.focus?.();
});
function logLineClass(line) {
  if (/error|exception|fatal|crash/i.test(line)) return 'is-error';
  if (/warn/i.test(line)) return 'is-warning';
  return '';
}
</script>

<template>
  <div class="instance-page">
    <button class="manager-back" type="button" @click="emit('close')">← Библиотека</button>

    <header class="manager-header">
      <div class="manager-identity">
        <div class="manager-icon"><InstanceIcon :icon="instance.icon" :size="64" /></div>
        <div class="manager-heading">
          <h1>{{ stripMinecraftFormatting(instance.name) }}</h1>
          <div class="manager-meta">
            <span>{{ loaderLabel(instance.loader) }} {{ instance.mc_version || 'версия не выбрана' }}</span>
            <span>◷ {{ formatPlaytime(instance.playtime_seconds) }}</span>
            <span>{{ instance.last_played_at ? `Последний запуск: ${formatDate(instance.last_played_at)}` : 'Ещё не запускался' }}</span>
            <span v-if="instance.group">{{ stripMinecraftFormatting(instance.group) }}</span>
          </div>
          <p v-if="instance.notes">{{ stripMinecraftFormatting(instance.notes) }}</p>
        </div>
      </div>
      <div class="manager-actions">
        <button class="btn manager-play" type="button" :disabled="launching || !!busy || state.busy || !instance.mc_version" @click="play()"><svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5.5v13c0 .8.9 1.3 1.6.9l10-6.5c.6-.4.6-1.4 0-1.8l-10-6.5C8.9 4.2 8 4.7 8 5.5Z"/></svg>{{ launching ? 'Запуск...' : 'Play' }}</button>
        <button class="manager-icon-btn" type="button" title="Настройки инстанса" aria-label="Настройки инстанса" @click="openSettings">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .34 1.87l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06A1.7 1.7 0 0 0 15 19.4a1.7 1.7 0 0 0-1 1.55V21a2 2 0 1 1-4 0v-.09A1.7 1.7 0 0 0 9 19.4a1.7 1.7 0 0 0-1.87.34l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06A1.7 1.7 0 0 0 4.6 15a1.7 1.7 0 0 0-1.55-1H3a2 2 0 1 1 0-4h.09A1.7 1.7 0 0 0 4.6 9a1.7 1.7 0 0 0-.34-1.87l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06A1.7 1.7 0 0 0 9 4.6a1.7 1.7 0 0 0 1-1.55V3a2 2 0 1 1 4 0v.09a1.7 1.7 0 0 0 1 1.51 1.7 1.7 0 0 0 1.87-.34l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06A1.7 1.7 0 0 0 19.4 9c.24.6.86 1 1.51 1H21a2 2 0 1 1 0 4h-.09a1.7 1.7 0 0 0-1.51 1z"/></svg>
        </button>
        <div class="manager-menu-wrap">
          <button class="manager-icon-btn" type="button" title="Ещё действия" aria-label="Ещё действия" aria-haspopup="menu" :aria-expanded="menuOpen" @click="menuOpen = !menuOpen">⋮</button>
          <div class="manager-menu-backdrop" v-if="menuOpen" @click="menuOpen = false"></div>
          <div class="manager-menu" role="menu" v-if="menuOpen">
            <button type="button" role="menuitem" @click="openSettings">✎ Настройки инстанса</button>
            <button type="button" @click="openFolder('game')">Папка игры</button>
            <button type="button" @click="openFolder('mods')">Папка mods</button>
            <button type="button" @click="openFolder('worlds')">Папка saves</button>
            <button type="button" @click="duplicateInstance">Копировать инстанс</button>
            <button type="button" @click="exportInstance">Экспорт инстанса</button>
            <button type="button" @click="activeTab = 'share'; menuOpen = false">Поделиться / импорт</button>
            <button class="danger" type="button" @click="deleteInstance">Удалить инстанс</button>
          </div>
        </div>
      </div>
    </header>

    <nav class="manager-tabs" aria-label="Управление инстансом" ref="managerTabsRef">
      <div ref="managerIndicatorRef" class="liquid-indicator" :style="managerIndicatorStyle" aria-hidden="true"></div>
      <button v-for="tab in tabs" :key="tab.id" :data-liquid-key="tab.id" type="button" :class="{ active: activeTab === tab.id }" :aria-current="activeTab === tab.id ? 'page' : undefined" :aria-pressed="activeTab === tab.id" @click="activeTab = tab.id">
        {{ tab.label }}<span v-if="tab.id === 'content'">{{ contentCount }}</span><span v-if="tab.id === 'worlds'">{{ content.worlds.length + servers.length }}</span>
      </button>
    </nav>

    <p class="ok-text manager-feedback" v-if="message">{{ stripMinecraftFormatting(message) }}</p>
    <p class="error-text manager-feedback" role="alert" v-if="error">{{ stripMinecraftFormatting(error) }}</p>

    <section v-if="activeTab === 'content'" class="manager-section">
      <div class="manager-toolbar">
        <label class="library-search manager-search"><span aria-hidden="true">⌕</span><input type="text" v-model="contentSearch" :placeholder="`Поиск контента (${contentCount})`" /></label>
        <XdSelect class="xd-select-toolbar" title="Тип контента" aria-label="Тип контента" :menu-min-width="240" v-model="contentFilter" :options="contentFilterOptions" />
        <XdSelect class="xd-select-toolbar" title="Сортировка" aria-label="Сортировка" :menu-min-width="220" v-model="contentSort" :options="contentSortOptions" />
        <input ref="contentUpload" class="manager-hidden-input" type="file" multiple @change="uploadContent" />
        <button class="btn secondary" type="button" :disabled="!!busy" @click="contentUpload.click()"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>Добавить файл</button>
        <button class="btn" type="button" @click="emit('open-catalog')">Найти в каталоге</button>
      </div>
      <p class="manager-hint">Загрузка файла добавит его в выбранный тип контента; если выбран весь контент — в моды. Отключённые файлы получают суффикс .disabled.</p>
      <p class="manager-hint" v-if="filteredContent.length > displayedContent.length">Показаны первые {{ displayedContent.length }} из {{ filteredContent.length }}. Уточни поиск, чтобы увидеть остальные.</p>
      <div class="manager-list" v-if="filteredContent.length">
        <article class="manager-row" v-for="item in displayedContent" :key="item.kind + item.filename">
          <div class="manager-file-icon" :data-kind="item.kind">{{ item.letter }}</div>
          <div class="manager-row-main"><strong>{{ stripMinecraftFormatting(item.name) }}</strong><span>{{ item.kindLabel }} · {{ stripMinecraftFormatting(item.filename) }} · {{ formatSize(item.size_bytes) }} · {{ formatDate(item.modified_at) }}</span></div>
          <span class="manager-state" :class="{ off: !item.enabled }">{{ item.enabled ? 'Включён' : 'Отключён' }}</span>
          <label class="switch"><input type="checkbox" :checked="item.enabled" :disabled="!!busy" @change="toggleContent(item)" /></label>
          <button class="manager-row-btn danger" type="button" title="Удалить" :disabled="!!busy" @click="deleteContent(item)">🗑</button>
        </article>
      </div>
      <div class="empty-state" v-else>Контента пока нет. Добавь файл или найди мод в каталоге — он установится именно в этот инстанс.</div>
    </section>

    <section v-else-if="activeTab === 'files'" class="manager-section">
      <div class="manager-toolbar">
        <div class="manager-breadcrumbs"><button type="button" @click="navigateFiles('')">.minecraft</button><template v-for="crumb in fileBreadcrumbs" :key="crumb.path"><span>›</span><button type="button" @click="navigateFiles(crumb.path)">{{ stripMinecraftFormatting(crumb.name) }}</button></template></div>
        <label class="library-search manager-search"><span aria-hidden="true">⌕</span><input type="text" v-model="fileSearch" placeholder="Поиск в папке" /></label>
        <button class="btn secondary" type="button" :disabled="!!busy" @click="createEntry(false)"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>Файл</button>
        <button class="btn secondary" type="button" :disabled="!!busy" @click="createEntry(true)"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>Папка</button>
        <input ref="fileUpload" class="manager-hidden-input" type="file" multiple @change="uploadFiles" />
        <button class="btn" type="button" :disabled="!!busy" @click="fileUpload.click()">Загрузить</button>
        <button class="manager-icon-btn small" type="button" title="Обновить" :disabled="!!busy" @click="navigateFiles(filesPath)">↻</button>
        <button class="btn secondary" type="button" :disabled="!!busy" @click="openFolder('game')">Открыть папку</button>
      </div>
      <p class="manager-hint" v-if="filteredFiles.length > displayedFiles.length">Показаны первые {{ displayedFiles.length }} из {{ filteredFiles.length }}. Уточни поиск, чтобы увидеть остальные.</p>
      <div class="manager-file-table" v-if="filteredFiles.length">
        <div class="manager-file-head"><span>Название</span><span>Размер</span><span>Изменён</span><span></span></div>
        <article class="manager-file-row" v-for="file in displayedFiles" :key="file.path">
          <button class="manager-file-name" type="button" @click="openEntry(file)"><span class="manager-entry-icon"><svg v-if="file.is_dir" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 7a2 2 0 0 1 2-2h4l2 2h6a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2Z"/></svg><svg v-else width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M7 3h7l5 5v13a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1Z"/><path d="M14 3v5h5"/></svg></span><span>{{ stripMinecraftFormatting(file.name) }}</span></button>
          <span>{{ file.is_dir ? 'Папка' : formatSize(file.size_bytes) }}</span>
          <span>{{ formatDate(file.modified_at) }}</span>
          <div class="manager-row-actions">
            <button type="button" title="Открыть в проводнике" @click="openEntryInExplorer(file)">↗</button>
            <button type="button" title="Переименовать" @click="renameEntry(file)">✎</button>
            <button type="button" title="Дублировать" @click="duplicateEntry(file)">⧉</button>
            <button class="danger" type="button" title="Удалить" @click="deleteEntry(file)">🗑</button>
          </div>
        </article>
      </div>
      <div class="empty-state" v-else>В этой папке пока пусто.</div>
    </section>

    <section v-else-if="activeTab === 'worlds'" class="manager-section">
      <div class="manager-toolbar">
        <label class="library-search manager-search"><span aria-hidden="true">⌕</span><input type="text" v-model="worldSearch" :placeholder="`Поиск миров и серверов (${content.worlds.length + servers.length})`" /></label>
        <button class="btn secondary" type="button" :disabled="!!busy" @click="openFolder('worlds')">Папка saves</button>
        <button class="btn" type="button" :disabled="!!busy" @click="startAddServer"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>Добавить сервер</button>
      </div>
      <form class="manager-server-form" v-if="serverFormOpen" @submit.prevent="saveServer">
        <label class="field">Название<input type="text" v-model="serverForm.name" placeholder="Мой сервер" /></label>
        <label class="field">Адрес<input type="text" v-model="serverForm.address" placeholder="play.example.com:25565" /></label>
        <button class="btn" type="submit" :disabled="!!busy">Сохранить</button>
        <button class="btn secondary" type="button" @click="cancelServerForm">Отмена</button>
      </form>
      <h2 class="manager-subtitle">Миры</h2>
      <p class="manager-hint" v-if="!quickWorldSupported">Быстрый вход прямо в мир поддерживает Minecraft 1.20+. Для этой версии кнопка просто запустит игру.</p>
      <p class="manager-hint" v-if="filteredWorlds.length > displayedWorlds.length">Показаны первые {{ displayedWorlds.length }} из {{ filteredWorlds.length }} миров. Уточни поиск, чтобы увидеть остальные.</p>
      <div class="manager-list" v-if="filteredWorlds.length">
        <article class="manager-row" v-for="world in displayedWorlds" :key="world.filename">
          <InstanceIcon :icon="instance.icon" :size="48" />
          <div class="manager-row-main"><strong>{{ stripMinecraftFormatting(world.name) }}</strong><span>Одиночный мир · {{ formatSize(world.size_bytes) }} · изменён {{ formatDate(world.modified_at) }}</span></div>
          <button class="btn" type="button" :disabled="launching || !!busy || state.busy" @click="play({ kind: 'world', value: world.filename })"><svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5.5v13c0 .8.9 1.3 1.6.9l10-6.5c.6-.4.6-1.4 0-1.8l-10-6.5C8.9 4.2 8 4.7 8 5.5Z"/></svg>Играть</button>
          <button class="manager-row-btn danger" type="button" title="Удалить мир" :disabled="!!busy" @click="deleteWorld(world)">🗑</button>
        </article>
      </div>
      <div class="empty-state" v-else>Миров пока нет. Создай мир в игре — он появится здесь.</div>
      <h2 class="manager-subtitle">Серверы</h2>
      <p class="manager-hint" v-if="filteredServers.length > displayedServers.length">Показаны первые {{ displayedServers.length }} из {{ filteredServers.length }} серверов. Уточни поиск, чтобы увидеть остальные.</p>
      <div class="manager-list" v-if="filteredServers.length">
        <article class="manager-row" v-for="server in displayedServers" :key="server.index + server.address">
          <img class="manager-server-icon" v-if="server.icon" :src="`data:image/png;base64,${server.icon}`" alt="" />
          <div class="manager-file-icon server" v-else>◎</div>
          <div class="manager-row-main"><strong>{{ stripMinecraftFormatting(server.name || server.address) }}</strong><span>{{ stripMinecraftFormatting(server.address) }}</span></div>
          <button class="btn" type="button" :disabled="launching || !!busy || state.busy" @click="play({ kind: 'server', value: server.address })"><svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5.5v13c0 .8.9 1.3 1.6.9l10-6.5c.6-.4.6-1.4 0-1.8l-10-6.5C8.9 4.2 8 4.7 8 5.5Z"/></svg>Играть</button>
          <button class="manager-row-btn" type="button" title="Изменить" @click="startEditServer(server)">✎</button>
          <button class="manager-row-btn danger" type="button" title="Удалить" @click="deleteServer(server)">🗑</button>
        </article>
      </div>
      <div class="empty-state" v-else>Серверов пока нет. Добавь сервер кнопкой выше — он запишется в servers.dat этого инстанса.</div>
    </section>

    <section v-else-if="activeTab === 'logs'" class="manager-section">
      <div class="manager-toolbar">
        <XdSelect class="xd-select-toolbar" title="Лог" aria-label="Лог" :menu-min-width="340" :model-value="selectedLog" :options="logOptions" @update:model-value="selectLog" />
        <label class="library-search manager-search"><span aria-hidden="true">⌕</span><input type="text" v-model="logSearch" placeholder="Фильтр строк лога" /></label>
        <button class="btn secondary" type="button" :disabled="!!busy" @click="refreshLogs">↻ Обновить</button>
        <button class="btn secondary" type="button" @click="copyText(displayedLogLines.join('\n'), logIsPartial ? 'Видимые строки лога скопированы.' : 'Лог скопирован.')">{{ logIsPartial ? 'Копировать видимые строки' : 'Копировать' }}</button>
        <button class="btn secondary" type="button" @click="downloadLog">{{ logIsPartial ? 'Скачать видимые строки' : 'Скачать' }}</button>
        <button class="btn danger" type="button" v-if="selectedLog !== 'live'" :disabled="!!busy" @click="deleteLog">Удалить</button>
        <button class="btn secondary" type="button" v-else :disabled="!state.logs.length" @click="clearLogs">Очистить</button>
      </div>
      <p class="manager-hint" v-if="logTruncated">Лог большой: загружены последние 2 МБ текста, начало файла не показано.</p>
      <p class="manager-hint" v-if="logIsPartial">Показаны последние {{ displayedLogLines.length }} из {{ filteredLogLines.length }} строк{{ logSearch.trim() ? ' по фильтру' : '' }}.</p>
      <div class="manager-console">
        <div v-if="displayedLogLines.length"><div v-for="(line, index) in displayedLogLines" :key="index" :class="logLineClass(line)">{{ line || ' ' }}</div></div>
        <div class="manager-console-empty" v-else>{{ logLoading ? 'Загружаю лог…' : logError ? stripMinecraftFormatting(logError) : selectedLog === 'live' ? 'Лог пуст. Сообщения установки и запуска появятся здесь.' : 'В этом логе нет строк по текущему фильтру.' }}</div>
      </div>
    </section>

    <section v-else class="manager-section">
      <div class="manager-share-grid">
        <article class="manager-share-card">
          <h2>Поделиться инстансом</h2>
          <p>Экспортируй инстанс в ZIP с модами, мирами, конфигами и настройками. Этот файл можно отправить другу и импортировать в xd launcher.</p>
          <div class="actions-row"><button class="btn" type="button" :disabled="!!busy" @click="exportInstance">Экспортировать ZIP</button><button class="btn secondary" type="button" @click="openFolder('instance')">Папка инстанса</button></div>
          <div class="manager-export-path" v-if="exportPath"><code>{{ stripMinecraftFormatting(exportPath) }}</code><button class="btn secondary small" type="button" @click="copyText(exportPath, 'Путь экспорта скопирован.')">Копировать путь</button></div>
        </article>
        <article class="manager-share-card">
          <h2>Импортировать инстанс</h2>
          <p>Укажи путь к ZIP, экспортированному из xd launcher, или к обычной папке игры в ZIP.</p>
          <label class="field">Путь к ZIP<input type="text" v-model="importPath" placeholder="…/instance.zip" @keyup.enter="importInstance" /></label>
          <div class="actions-row"><button class="btn" type="button" :disabled="!!busy" @click="importInstance">Импортировать</button></div>
        </article>
        <article class="manager-share-card">
          <h2>Копия и сводка</h2>
          <p>{{ stripMinecraftFormatting(instance.name) }} · {{ loaderLabel(instance.loader) }} {{ instance.mc_version }} · {{ contentCount }} файлов контента · {{ content.worlds.length }} миров · {{ servers.length }} серверов.</p>
          <div class="actions-row">
            <button class="btn secondary" type="button" :disabled="!!busy" @click="duplicateInstance">Копировать инстанс</button>
            <button class="btn secondary" type="button" @click="copyText(`${stripMinecraftFormatting(instance.name)} — ${loaderLabel(instance.loader)} ${instance.mc_version}`, 'Сводка скопирована.')">Копировать сводку</button>
          </div>
        </article>
      </div>
    </section>

    <div class="manager-modal-backdrop" v-if="editor" @click.self="closeEditor">
      <section ref="editorModalRef" class="manager-modal manager-editor" role="dialog" aria-modal="true" :aria-label="`Редактор файла ${stripMinecraftFormatting(editor.path)}`">
        <header><div><h2>{{ stripMinecraftFormatting(editor.path) }}</h2><span>{{ formatSize(editor.size_bytes) }} · {{ formatDate(editor.modified_at) }}</span></div><button class="manager-icon-btn small" type="button" aria-label="Закрыть" @click="closeEditor"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button></header>
        <textarea v-model="editorContent" spellcheck="false"></textarea>
        <footer><button class="btn secondary" type="button" @click="closeEditor">Закрыть</button><button class="btn" type="button" :disabled="!!busy" @click="saveEditor">Сохранить файл</button></footer>
      </section>
    </div>

    <div class="manager-modal-backdrop" v-if="settingsOpen" @click.self="closeSettings">
      <section ref="settingsModalRef" class="manager-modal manager-settings" role="dialog" aria-modal="true" aria-label="Настройки инстанса">
        <header><div><h2>Настройки инстанса</h2><span>0 в RAM и разрешении означает наследовать глобальные настройки.</span></div><button class="manager-icon-btn small" type="button" aria-label="Закрыть" @click="closeSettings"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button></header>
        <div class="form-grid">
          <label class="field">Название<input type="text" v-model="draft.name" /></label>
          <label class="field">Версия Minecraft<XdCombobox v-model="draft.mc_version" :options="versions" aria-label="Версия Minecraft" /></label>
          <label class="field">Загрузчик<XdSelect class="xd-select-field" aria-label="Загрузчик" v-model="draft.loader" :options="loaderOptions" /></label>
          <label class="field">Группа<XdCombobox v-model="draft.group" :options="groups" aria-label="Группа" /></label>
          <div class="field emoji-field"><span>Реалистичные иконки</span><InstanceIconPicker v-model="draft.icon" /></div>
          <label class="field">Аккаунт<XdSelect class="xd-select-field" aria-label="Аккаунт" v-model="accountSelectValue" :options="accountOptions" /></label>
          <label class="field">RAM, МБ<input type="text" inputmode="numeric" v-model.number="draft.ram_mb" /></label>
          <label class="field">Ширина окна<input type="text" inputmode="numeric" v-model.number="draft.resolution_w" /></label>
          <label class="field">Высота окна<input type="text" inputmode="numeric" v-model.number="draft.resolution_h" /></label>
          <label class="field">Сервер для автоподключения<input type="text" v-model="draft.server_address" placeholder="play.example.com:25565" /></label>
          <label class="field">Путь к Java<input type="text" v-model="draft.java_path" placeholder="Пусто — глобальная или авто-Java" /></label>
          <label class="field">Команда перед запуском<input type="text" v-model="draft.pre_launch_command" placeholder="Необязательно" /></label>
          <label class="field">Команда после выхода<input type="text" v-model="draft.post_exit_command" placeholder="Необязательно" /></label>
        </div>
        <label class="switch manager-settings-wide"><input type="checkbox" v-model="draft.fps_boost" /> Буст FPS — моды оптимизации, JVM-флаги и облегчённая графика</label>
        <p class="manager-settings-wide" v-if="draft.fps_boost && draft.fps_boost_skipped?.length">Под эту версию не нашлись моды буста: {{ draft.fps_boost_skipped.join(', ') }}. Остальной набор и настройки графики применены.</p>
        <label class="field manager-settings-wide">Дополнительные JVM-аргументы<textarea class="instance-notes-input" v-model="draft.java_args" placeholder="Например: -XX:+UseZGC"></textarea></label>
        <label class="field manager-settings-wide">Заметки<textarea class="instance-notes-input" v-model="draft.notes"></textarea></label>
        <footer><button class="btn secondary" type="button" @click="closeSettings">Отмена</button><button class="btn" type="button" :disabled="!!busy" @click="saveSettings">Сохранить инстанс</button></footer>
      </section>
    </div>
  </div>
</template>
