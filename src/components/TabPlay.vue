<script setup>
import { computed, defineAsyncComponent, ref, watch } from 'vue';
import { state, api, launch, beginOperation, canStartOperation, endOperation } from '../api.js';
import { promptDialog } from '../dialog.js';
import { browse } from '../browseState.js';
import InstanceIcon from './InstanceIcon.vue';
import XdSelect from './XdSelect.vue';
import { stripMinecraftFormatting } from '../minecraftText.js';

const InstanceManager = defineAsyncComponent(() => import('./InstanceManager.vue'));
const CreateInstanceModal = defineAsyncComponent(() => import('./CreateInstanceModal.vue'));

const loaderOptions = [
  { value: 'vanilla', label: 'Vanilla' },
  { value: 'fabric', label: 'Fabric' },
  { value: 'forge', label: 'Forge' },
  { value: 'neoforge', label: 'NeoForge' },
  { value: 'optifine', label: 'OptiFine' },
];
const search = ref('');
const groupFilter = ref('all');
const sortBy = ref('last');
const busyAction = ref('');
const message = ref('');
const error = ref('');
const createOpen = ref(false);
const createGroup = ref('');
const managerOpen = ref(false);
const versions = computed(() => [...new Set([...state.installedVersions, ...state.releaseVersions])]);
const selectedInstance = computed(() => state.instances.find((i) => i.id === state.config?.selected_instance) || state.instances[0] || null);
const groups = computed(() => [...new Set(state.instances.map((i) => i.group).filter(Boolean))].sort((a, b) => a.localeCompare(b, 'ru')));
const librarySortOptions = [
  { value: 'last', label: 'Сортировка: недавно игранные' },
  { value: 'name', label: 'Сортировка: по названию' },
  { value: 'created', label: 'Сортировка: сначала новые' },
  { value: 'playtime', label: 'Сортировка: по времени игры' },
];
const groupOptions = computed(() => [{ value: 'all', label: 'Все группы' }, ...groups.value.map((g) => ({ value: g, label: g }))]);
const filteredInstances = computed(() => {
  const q = search.value.trim().toLowerCase();
  const list = state.instances.filter((i) => {
    if (groupFilter.value !== 'all' && i.group !== groupFilter.value) return false;
    if (!q) return true;
    return [i.name, i.mc_version, i.loader, i.group, i.notes].map((value) => String(value || '')).join(' ').toLowerCase().includes(q);
  });
  return [...list].sort((a, b) => {
    if (sortBy.value === 'name') return String(a.name || '').localeCompare(String(b.name || ''), 'ru');
    if (sortBy.value === 'created') return (Number(b.created_at) || 0) - (Number(a.created_at) || 0);
    if (sortBy.value === 'playtime') return (Number(b.playtime_seconds) || 0) - (Number(a.playtime_seconds) || 0);
    return (Number(b.last_played_at) || 0) - (Number(a.last_played_at) || 0);
  });
});
const selectedAccount = computed(() => {
  const cfg = state.config;
  if (!cfg || !cfg.accounts.length) return null;
  return cfg.accounts[Math.min(Math.max(cfg.selected_account, 0), cfg.accounts.length - 1)];
});
const recentInstances = computed(() => [...state.instances]
  .sort((a, b) => (Number(b.last_played_at) || Number(b.created_at) || 0) - (Number(a.last_played_at) || Number(a.created_at) || 0))
  .slice(0, 5));
const groupedInstances = computed(() => {
  const map = new Map();
  for (const instance of filteredInstances.value) {
    const name = instance.group || '';
    if (!map.has(name)) map.set(name, []);
    map.get(name).push(instance);
  }
  return [...map.entries()]
    .map(([name, instances]) => ({ key: name || '__ungrouped', name, instances }))
    .sort((a, b) => {
      if (!a.name) return 1;
      if (!b.name) return -1;
      return a.name.localeCompare(b.name, 'ru');
    });
});
const collapsedGroups = ref({});
function openCreate(group = '') {
  createGroup.value = group;
  managerOpen.value = false;
  state.instancePageOpen = false;
  createOpen.value = true;
}
async function createNewGroup() {
  const name = await promptDialog('Как назвать новую группу?', '', { title: 'Новая группа', confirmText: 'Продолжить' });
  const group = stripMinecraftFormatting(name || '').trim();
  if (!group) return;
  if (groups.value.includes(group)) {
    groupFilter.value = group;
    message.value = `Группа «${group}» уже есть.`;
    return;
  }
  message.value = `Создай инстанс в пользовательской настройке, чтобы группа «${group}» появилась в библиотеке.`;
  openCreate(group);
}
async function refreshInstancesAfter(action, fallback) {
  try {
    return await api.listInstances();
  } catch (e) {
    error.value = `${action}, но не удалось обновить список инстансов: ${stripMinecraftFormatting(String(e))}`;
    return fallback;
  }
}
async function handleCreated(instance, text, options = {}) {
  createOpen.value = false;
  createGroup.value = '';
  const fallback = state.instances.some((i) => i.id === instance.id) ? state.instances : [...state.instances, instance];
  state.instances = await refreshInstancesAfter('Инстанс создан', fallback);
  const created = state.instances.find((i) => i.id === instance.id) || instance;
  try {
    await persistSelected(created);
  } catch (e) {
    error.value = `${error.value ? `${error.value} ` : ''}Инстанс создан, но не удалось сохранить его как выбранный: ${stripMinecraftFormatting(String(e))}`;
  }
  const launching = options?.launch !== false && created.mc_version ? playInstance(created) : null;
  message.value = text || `Инстанс «${created.name}» создан.`;
  if (launching) await launching;
}
watch(() => state.showCreateInstance, (show) => {
  if (!show) return;
  openCreate();
  state.showCreateInstance = false;
}, { immediate: true });
function toggleGroup(key) {
  collapsedGroups.value = { ...collapsedGroups.value, [key]: !collapsedGroups.value[key] };
}
async function openManager(instance) {
  const selected = await selectInstance(instance);
  // Открываем менеджер только для фактически выбранного инстанса: при busy
  // или ошибке выбора fallback selectedInstance мог совпасть случайно.
  if (selected && state.config?.selected_instance === instance.id && selectedInstance.value?.id === instance.id) {
    managerOpen.value = true;
    state.instancePageOpen = true;
  } else {
    managerOpen.value = false;
    state.instancePageOpen = false;
  }
}
function openActions(instance) { openManager(instance); }
function closeManager() {
  managerOpen.value = false;
  state.instancePageOpen = false;
}
function handleManagerUpdated(updated) {
  state.instances = state.instances.map((i) => i.id === updated.id ? updated : i);
  if (state.config?.selected_instance === updated.id) syncSelected(updated);
}
async function handleManagerDeleted(remaining) {
  state.instances = remaining;
  closeManager();
  try {
    await persistSelected(state.instances[0] || null);
  } catch (e) {
    error.value = `Инстанс удалён, но не удалось сохранить новый выбранный инстанс: ${stripMinecraftFormatting(String(e))}`;
  }
  message.value = 'Инстанс удалён.';
}
async function handleManagerDuplicated({ copy, originalId }) {
  const fallback = state.instances.some((i) => i.id === copy.id) ? state.instances : [...state.instances, copy];
  state.instances = await refreshInstancesAfter('Копия создана', fallback);
  const target = state.instances.find((i) => i.id === originalId) || state.instances.find((i) => i.id === copy.id) || copy;
  try {
    await persistSelected(target);
  } catch (e) {
    error.value = `${error.value ? `${error.value} ` : ''}Копия создана, но не удалось сохранить выбранный инстанс: ${stripMinecraftFormatting(String(e))}`;
  }
  message.value = `Создана копия «${copy.name}».`;
}
async function handleManagerImported(imported) {
  const fallback = state.instances.some((i) => i.id === imported.id) ? state.instances : [...state.instances, imported];
  state.instances = await refreshInstancesAfter('Инстанс импортирован', fallback);
  const target = state.instances.find((i) => i.id === imported.id) || imported;
  try {
    await persistSelected(target);
  } catch (e) {
    error.value = `${error.value ? `${error.value} ` : ''}Инстанс импортирован, но не удалось сохранить его как выбранный: ${stripMinecraftFormatting(String(e))}`;
  }
  message.value = `Инстанс «${imported.name}» импортирован.`;
}
function handleManagerExported(path) { message.value = `Экспорт готов: ${path}`; }
function openCatalog() {
  // «Найти в каталоге» со страницы инстанса: каталог сразу ставит в этот инстанс.
  browse.instanceId = state.config?.selected_instance || '';
  browse.openProjectId = '';
  state.requestedTab = 'mods';
}
async function openInstancesFolder() {
  error.value = '';
  try {
    await api.openFolder('@instances');
  } catch (e) {
    error.value = `Не удалось открыть папку instances: ${stripMinecraftFormatting(String(e))}`;
  }
}

function loaderLabel(value) { return loaderOptions.find((o) => o.value === value)?.label || value || 'Vanilla'; }
function formatDate(seconds) {
  const value = Number(seconds);
  if (!Number.isFinite(value) || value <= 0) return 'ещё не запускался';
  const date = new Date(value * 1000);
  if (Number.isNaN(date.getTime())) return '—';
  return date.toLocaleString('ru-RU', { day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' });
}
async function runAction(label, fn, kind = 'general') {
  if (busyAction.value) return false;
  if (!canStartOperation(kind)) {
    error.value = 'Дождись окончания текущей операции, затем попробуй ещё раз.';
    return false;
  }
  beginOperation(kind);
  busyAction.value = label;
  error.value = '';
  message.value = '';
  try { await fn(); return true; }
  catch (e) { error.value = stripMinecraftFormatting(String(e)); return false; }
  finally {
    busyAction.value = '';
    endOperation(kind);
  }
}
function syncSelected(instance) {
  if (!state.config) return;
  if (!instance) {
    state.config.selected_instance = '';
    return;
  }
  state.config.selected_instance = instance.id;
  state.config.last_version = instance.mc_version;
  state.config.last_loader = instance.loader;
}
async function persistSelected(instance) {
  if (!instance) {
    syncSelected(null);
    return;
  }
  await api.selectInstance(instance.id);
  syncSelected(instance);
}
watch(groups, (available) => {
  if (groupFilter.value !== 'all' && !available.includes(groupFilter.value)) groupFilter.value = 'all';
});
async function refreshInstances() {
  await runAction('refresh', async () => {
    state.instances = await api.listInstances();
    if (!state.instances.some((instance) => instance.id === state.config?.selected_instance)) {
      await persistSelected(state.instances[0] || null);
    }
    message.value = 'Список инстансов обновлён.';
  });
}
async function selectInstance(instance) {
  if (!instance) return false;
  if (state.config?.selected_instance === instance.id) return true;
  return runAction('select', () => persistSelected(instance));
}
async function playInstance(instance, quickPlay = null) {
  if (!instance?.mc_version || busyAction.value) return;
  if (!canStartOperation('launch')) {
    state.error = 'Дождись окончания текущей операции, затем запусти игру ещё раз.';
    return;
  }
  // Занимаем действие синхронно, до первого await: иначе второй клик по
  // карточке успевает пройти проверку и запустить игру ещё раз.
  busyAction.value = 'launch';
  error.value = '';
  message.value = '';
  try {
    if (instance.id !== state.config?.selected_instance) await persistSelected(instance);
    await launch(instance.mc_version, instance.loader, instance.id, quickPlay);
    state.instances = await api.listInstances();
    const refreshed = state.instances.find((item) => item.id === instance.id);
    if (refreshed) syncSelected(refreshed);
  } catch (e) {
    error.value = stripMinecraftFormatting(String(e));
  } finally {
    if (busyAction.value === 'launch') busyAction.value = '';
  }
}
</script>

<template>

  <InstanceManager
    v-if='managerOpen && selectedInstance'
    :instance='selectedInstance'
    :versions='versions'
    :groups='groups'
    :accounts='state.config.accounts'
    :launching='state.busy || !!busyAction'
    @close='closeManager'
    @play='(quickPlay) => playInstance(selectedInstance, quickPlay)'
    @updated='handleManagerUpdated'
    @deleted='handleManagerDeleted'
    @duplicated='handleManagerDuplicated'
    @imported='handleManagerImported'
    @exported='handleManagerExported'
    @open-catalog='openCatalog'
  />
  <div class='modrinth-home' v-else>
    <CreateInstanceModal v-if='createOpen' :versions='versions' :initial-group='createGroup' @close='createOpen = false; createGroup = ""' @created='handleCreated' />
    <section class='jump-in' v-if="recentInstances.length && !search && groupFilter === 'all'">
      <h2>Продолжить играть</h2>
      <div class='jump-list'>
        <article class='jump-card' :class="{ selected: selectedInstance && selectedInstance.id === instance.id }" v-for='instance in recentInstances' :key='instance.id' title='Запустить сразу' role='button' tabindex='0' :aria-label='`Запустить инстанс ${stripMinecraftFormatting(instance.name)}`' :aria-current="selectedInstance && selectedInstance.id === instance.id ? 'true' : undefined" @click='playInstance(instance)' @contextmenu.prevent='openActions(instance)' @keydown.enter.self.prevent='playInstance(instance)' @keydown.space.self.prevent='playInstance(instance)'>
          <div class='jump-icon'><InstanceIcon :icon='instance.icon' :size='48' /></div>
          <div class='jump-main'>
            <div class='jump-name'>{{ stripMinecraftFormatting(instance.name) }}</div>
            <div class='jump-meta'>{{ loaderLabel(instance.loader) }} {{ instance.mc_version || '' }} <span aria-hidden='true'>•</span> {{ instance.last_played_at ? formatDate(instance.last_played_at) : 'ещё не запускался' }}</div>
          </div>
          <button class='btn jump-play' type='button' :disabled='state.busy || !!busyAction || !instance.mc_version' @click.stop='playInstance(instance)'><svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5.5v13c0 .8.9 1.3 1.6.9l10-6.5c.6-.4.6-1.4 0-1.8l-10-6.5C8.9 4.2 8 4.7 8 5.5Z"/></svg>{{ state.runningInstanceId ? 'Запуск...' : state.busy ? 'Идёт операция...' : 'Играть' }}</button>
          <button class='overflow-btn' type='button' title='Открыть инстанс' aria-label='Открыть инстанс' @click.stop='openActions(instance)'>•••</button>
        </article>
      </div>
    </section>

    <section class='library-section'>
      <h2>Библиотека</h2>
      <div class='library-toolbar'>
        <label class='library-search'><span aria-hidden='true'>⌕</span><input type='text' v-model='search' placeholder='Поиск' title='Поиск инстансов' aria-label='Поиск инстансов' /></label>
        <button class='btn secondary' type='button' :disabled='!!busyAction' @click='createNewGroup'><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 7a2 2 0 0 1 2-2h4l2 2h6a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2Z"/><path d="M12 11v6M9 14h6"/></svg>Новая группа</button>
        <button class='btn' type='button' :disabled='!!busyAction' @click='openCreate'><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>Новый инстанс</button>
      </div>
      <div class='library-subtoolbar'>
        <XdSelect class='library-select' title='Сортировка' aria-label='Сортировка' :menu-min-width='300' v-model='sortBy' :options='librarySortOptions' />
        <span class='toolbar-divider' aria-hidden='true'></span>
        <XdSelect class='library-select' title='Группа' aria-label='Группа' :menu-min-width='220' v-model='groupFilter' :options='groupOptions' />
        <button class='btn secondary small' type='button' :disabled='!!busyAction' @click='refreshInstances'>↻ Обновить</button>
        <button class='btn secondary small' type='button' :disabled='!!busyAction' @click='openInstancesFolder'>Папка instances</button>
        <span class='toolbar-spacer'></span>
        <span class='pill' v-if='selectedAccount'><span class='pill-dot'></span>{{ stripMinecraftFormatting(selectedAccount.username) }}</span>
        <span class='pill danger' v-else>Нет аккаунта</span>
      </div>
      <p class='ok-text' role='status' v-if='message'>{{ stripMinecraftFormatting(message) }}</p>
      <p class='error-text' role='alert' v-if='error'>{{ stripMinecraftFormatting(error) }}</p>


      <div class='instance-group' v-for='group in groupedInstances' :key='group.key'>
        <button class='group-head' type='button' v-if='groupedInstances.length > 1 || group.name' :aria-expanded='!collapsedGroups[group.key]' @click='toggleGroup(group.key)'>
          <span class='group-chevron' :class="{ collapsed: collapsedGroups[group.key] }" aria-hidden='true'>⌄</span>
          <span>{{ stripMinecraftFormatting(group.name) || 'Без группы' }}</span>
          <span class='group-count'>{{ group.instances.length }}</span>
        </button>
        <div class='modrinth-instance-grid' v-if='!collapsedGroups[group.key]'>
          <article class='modrinth-instance-card' :class="{ selected: selectedInstance && selectedInstance.id === instance.id }" v-for='instance in group.instances' :key='instance.id' :title='stripMinecraftFormatting(instance.notes || instance.name)' role='button' tabindex='0' :aria-label='`Запустить инстанс ${stripMinecraftFormatting(instance.name)}`' :aria-current="selectedInstance && selectedInstance.id === instance.id ? 'true' : undefined" @click='playInstance(instance)' @contextmenu.prevent='openActions(instance)' @keydown.enter.self.prevent='playInstance(instance)' @keydown.space.self.prevent='playInstance(instance)'>
            <div class='modrinth-instance-icon'>
              <InstanceIcon :icon='instance.icon' :size='160' />
              <button class='modrinth-instance-play' type='button' title='Играть' aria-label='Играть' :disabled='state.busy || !!busyAction || !instance.mc_version' @click.stop='playInstance(instance)'><svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5.5v13c0 .8.9 1.3 1.6.9l10-6.5c.6-.4.6-1.4 0-1.8l-10-6.5C8.9 4.2 8 4.7 8 5.5Z"/></svg></button>
            </div>
            <div class='modrinth-instance-name'>{{ stripMinecraftFormatting(instance.name) }}</div>
            <div class='modrinth-instance-meta'>{{ loaderLabel(instance.loader) }} {{ instance.mc_version || 'версия не выбрана' }}</div>
            <button class='modrinth-instance-overflow' type='button' title='Открыть инстанс' aria-label='Открыть инстанс' @click.stop='openActions(instance)'>•••</button>
          </article>
        </div>
      </div>
      <div class='empty-state' v-if='!filteredInstances.length'>{{ state.instances.length ? 'Инстансы по этому поиску не найдены.' : 'Инстансов пока нет. Нажми «Новый инстанс».' }}</div>
    </section>

  </div>
</template>
