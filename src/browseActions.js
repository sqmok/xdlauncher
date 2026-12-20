// Установка проектов из каталога: быстрая (из карточки) и конкретной версии (со страницы проекта).
import { api, beginInstanceOperation, beginOperation, canStartInstanceOperation, canStartOperation, endInstanceOperation, endOperation, launch, refreshLauncherState, state } from './api.js';
import { alertDialog, confirmDialog } from './dialog.js';
import { browse, friendlyError, instanceModLoader, refreshInstalled, runSearch, targetInstance } from './browseState.js';
import { stripMinecraftFormatting } from './minecraftText.js';

function errText(e) { return friendlyError(e); }

function setPreparing(projectId, on) {
  const next = { ...browse.preparing };
  if (on) next[projectId] = true; else delete next[projectId];
  browse.preparing = next;
}

function notify(kind, text) {
  browse.notice = { kind, text: stripMinecraftFormatting(text), at: Date.now() };
  const at = browse.notice.at;
  setTimeout(() => { if (browse.notice?.at === at) browse.notice = null; }, 6000);
}

export const isInstalled = (projectId) => browse.installedInstanceId === targetInstance.value?.id && !!browse.installed[projectId];
export const isInstalling = (projectId) => !!browse.installing[projectId] || !!browse.preparing[projectId];

function pickVersion(list) {
  return (Array.isArray(list) ? list : []).find((v) => v.versionType === 'release') || (Array.isArray(list) ? list[0] : null) || null;
}

/** Совместимые с инстансом версии проекта (для модов — по загрузчику, для всех — по версии игры). */
export async function compatibleVersions(projectId, projectType, instance = targetInstance.value, source = browse.source) {
  if (!instance) return [];
  const loaders = projectType === 'mod' ? [instanceModLoader(instance)].filter(Boolean) : projectType === 'datapack' && source === 'modrinth' ? ['datapack'] : [];
  const gameVersions = projectType === 'map' ? [] : instance.mc_version ? [instance.mc_version] : [];
  return source === 'modrinth'
    ? api.modrinthProjectVersions(projectId, loaders, gameVersions)
    : api.sourceProjectVersions(source, projectType, projectId, loaders, gameVersions);
}

async function checkInstance(projectType, instance = targetInstance.value) {
  const inst = instance;
  if (!inst) { await alertDialog('Сначала создай инстанс на главной.', { title: 'Нет инстанса' }); return null; }
  if (projectType === 'mod' && !instanceModLoader(inst)) {
    await alertDialog(`В инстансе «${inst.name}» загрузчик ${inst.loader}. Для модов нужен Fabric, Forge или NeoForge — смени загрузчик в настройках инстанса.`, { title: 'Моды не поддерживаются' });
    return null;
  }
  return inst;
}

function resolveContextInstance(context) {
  if (context.instanceId) return state.instances.find((i) => i.id === context.instanceId) || null;
  return context.instance || targetInstance.value;
}

/** Установка конкретной версии в целевой инстанс (или нового инстанса для модпака). */
export async function installVersion(projectId, projectType, version, title, world = '', icon = '', context = {}) {
  if (!version || browse.installing[projectId]) return false;
  const source = context.source || browse.source;
  const type = context.projectType || projectType;
  if (type === 'modpack') return installModpackVersion(projectId, version, title, icon, source);
  const inst = await checkInstance(type, resolveContextInstance(context));
  if (!inst) return false;
  if (type === 'datapack' && !world) {
    await alertDialog('Выбери мир, в который поставить датапак.', { title: 'Нужен мир' });
    return false;
  }
  if (state.runningInstanceId && state.runningInstanceId === inst.id) {
    notify('error', `Инстанс «${inst.name}» сейчас запущен. Закрой игру перед установкой.`);
    return false;
  }
  if (context.instanceId && targetInstance.value?.id !== context.instanceId) {
    notify('warn', 'Целевой инстанс изменился. Дождись обновления каталога и повтори установку.');
    return false;
  }
  if (!canStartOperation('install') || !canStartInstanceOperation(inst.id, 'install')) {
    notify('error', 'Дождись окончания текущей операции, затем повтори установку.');
    return false;
  }
  browse.installing = { ...browse.installing, [projectId]: true };
  beginOperation('install');
  beginInstanceOperation(inst.id, 'install');
  try {
    const r = source === 'modrinth'
      ? await api.modrinthInstallVersion(version.id, inst.id, world || null)
      : await api.sourceInstallVersion(source, type, projectId, version, title, inst.id, world || null);
    await refreshInstalled(inst.id);
    if (browse.hideInstalled && targetInstance.value?.id === inst.id && !browse.openProjectId) await runSearch();
    const deps = (r?.installed || []).slice(1);
    const extra = deps.length ? ` + зависимости: ${deps.join(', ')}` : '';
    notify('ok', type === 'map' ? `Карта «${title}» установлена в «${inst.name}» — мир уже в saves` : `${title} ${version.versionNumber || ''} установлен в «${inst.name}»${extra}`);
    const missing = (r?.skipped || []).filter((s) => String(s).startsWith('зависимость'));
    if (missing.length) notify('warn', `Не найдено: ${missing.join('; ')}`);
    return true;
  } catch (e) {
    notify('error', `${title}: ${errText(e)}`);
    return false;
  } finally {
    endInstanceOperation(inst.id, 'install');
    endOperation('install');
    const next = { ...browse.installing };
    delete next[projectId];
    browse.installing = next;
  }
}

async function installModpackVersion(projectId, version, title, icon = '', source = browse.source) {
  const ok = await confirmDialog(`Создать новый инстанс из модпака «${title}» ${version.versionNumber || ''}? Лаунчер скачает все моды и настройки сборки, а затем сразу запустит игру.`, { title: 'Установка модпака', confirmText: 'Создать и запустить' });
  if (!ok) return false;
  if (!canStartOperation('install')) {
    notify('error', 'Дождись окончания текущей операции, затем повтори установку.');
    return false;
  }
  browse.installing = { ...browse.installing, [projectId]: true };
  beginOperation('install');
  let inst = null;
  try {
    inst = source === 'modrinth'
      ? await api.modrinthInstallModpack(version.id, icon || 'chest')
      : await api.sourceInstallModpack(source, projectId, version, title, icon || 'chest');
    await refreshLauncherState();
    notify('ok', `Модпак «${title}» установлен как инстанс «${inst.name}» (${inst.loader} ${inst.mc_version})`);
  } catch (e) {
    notify('error', `${title}: ${errText(e)}`);
    return false;
  } finally {
    endOperation('install');
    const next = { ...browse.installing };
    delete next[projectId];
    browse.installing = next;
  }
  if (inst?.mc_version) {
    const launched = await launch(inst.mc_version, inst.loader, inst.id);
    if (!launched || state.error) notify('error', state.error || 'Модпак установлен, но игра не запустилась.');
  }
  return true;
}

/** Кнопка «Установить» на карточке: лучшая совместимая версия в один клик. */
export async function quickInstall(hit) {
  const projectId = hit.project_id;
  const projectType = browse.projectType;
  const source = browse.source;
  const instance = targetInstance.value;
  const context = { source, projectType, instance, instanceId: instance?.id || '' };
  const searchContext = { query: browse.query, page: browse.page, perPage: browse.perPage, sort: browse.sort, hideInstalled: browse.hideInstalled };
  const contextStillCurrent = () => !browse.resultsStale && browse.source === source && browse.projectType === projectType && targetInstance.value?.id === context.instanceId && browse.query === searchContext.query && browse.page === searchContext.page && browse.perPage === searchContext.perPage && browse.sort === searchContext.sort && browse.hideInstalled === searchContext.hideInstalled;
  if (browse.resultsStale) {
    notify('warn', 'Список каталога обновляется. Дождись новых карточек и повтори установку.');
    return;
  }
  if (projectType === 'datapack') { browse.openProjectId = projectId; return; }
  if (browse.preparing[projectId] || browse.installing[projectId]) return;
  setPreparing(projectId, true);
  try {
    let list;
    if (projectType === 'modpack') {
      list = source === 'modrinth'
        ? await api.modrinthProjectVersions(projectId, [], [])
        : await api.sourceProjectVersions(source, projectType, projectId, [], []);
    } else {
      if (!(await checkInstance(projectType, instance))) return;
      list = await compatibleVersions(projectId, projectType, instance, source);
    }
    if (!contextStillCurrent()) return;
    const version = pickVersion(list);
    if (!version) {
      const where = projectType === 'modpack' ? '' : ` для ${projectType === 'mod' ? `${instance?.loader || ''} ` : ''}${instance?.mc_version || ''}`;
      notify('error', `${hit.name}: нет доступной версии${where}`);
      return;
    }
    await installVersion(projectId, projectType, version, hit.name, '', hit.icon_url || '', context);
  } catch (e) {
    if (contextStillCurrent()) notify('error', `${hit.name}: ${errText(e)}`);
  } finally {
    setPreparing(projectId, false);
  }
}

export { notify };
