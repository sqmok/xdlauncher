<script setup>
import { computed, onMounted, ref } from 'vue';
import { applyConfigResponse, beginOperation, canStartOperation, endOperation, saveConfigPatch, state, api } from '../api.js';
import AccountAvatar from './AccountAvatar.vue';
import { confirmDialog } from '../dialog.js';
import { stripMinecraftFormatting } from '../minecraftText.js';

const modes = [
  { value: 'offline', label: 'Офлайн', hint: 'Быстрый вход только по нику, без пароля.' },
  { value: 'microsoft', label: 'Microsoft', hint: 'Откроется браузер для официального входа Microsoft.' },
  { value: 'elyby', label: 'ely.by', hint: 'Вход через аккаунт ely.by.' },
  { value: 'xd-login', label: 'xd вход', hint: 'Вход в существующий xdaccount.' },
  { value: 'xd-register', label: 'xd регистрация', hint: 'Создание нового xdaccount.' },
];

const mode = ref('offline');
const username = ref('');
const password = ref('');
const busy = ref(false);
const error = ref('');

const activeMode = computed(() => modes.find((m) => m.value === mode.value) || modes[0]);
const canSubmit = computed(() => {
  if (busy.value || (state.busy && !canStartOperation('account'))) return false;
  if (mode.value === 'microsoft') return true;
  if (!username.value.trim()) return false;
  return mode.value === 'offline' || Boolean(password.value);
});

onMounted(() => { void api.refreshAccountAvatars(); });

async function submit() {
  if (!canSubmit.value) return;
  if (!canStartOperation('account')) { error.value = 'Дождись окончания текущей операции и повтори вход.'; return; }
  busy.value = true;
  error.value = '';
  beginOperation('account');
  try {
    const name = username.value.trim();
    let config;
    if (mode.value === 'offline') config = await api.addOffline(name);
    else if (mode.value === 'microsoft') config = await api.loginMicrosoft();
    else if (mode.value === 'elyby') config = await api.loginElyby(name, password.value);
    else if (mode.value === 'xd-login') config = await api.loginXd(name, password.value);
    else config = await api.registerXd(name, password.value);
    applyConfigResponse(config);
    password.value = '';
  } catch (e) {
    error.value = stripMinecraftFormatting(String(e).replace(/^.*Error\b[:\s]*/, ''));
  } finally {
    endOperation('account');
    busy.value = false;
  }
}

async function removeAccount(i) {
  if (busy.value) return;
  const account = state.config.accounts[i];
  if (!account) return;
  if (!(await confirmDialog(`Удалить аккаунт «${account.username}» из лаунчера?`, { title: 'Удалить аккаунт', confirmText: 'Удалить', danger: true }))) return;
  if (!canStartOperation('account')) { error.value = 'Дождись окончания текущей операции и повтори удаление.'; return; }
  busy.value = true;
  error.value = '';
  beginOperation('account');
  try {
    applyConfigResponse(await api.removeAccount(i));
  } catch (e) {
    error.value = stripMinecraftFormatting(String(e));
  } finally {
    endOperation('account');
    busy.value = false;
  }
}

let selectAccountSeq = 0;
async function selectAccount(i) {
  if (busy.value || i === state.config.selected_account || !state.config.accounts[i]) return;
  const seq = ++selectAccountSeq;
  const previous = state.config.selected_account;
  state.config.selected_account = i;
  error.value = '';
  try {
    await saveConfigPatch({ selected_account: i });
  } catch (e) {
    // Поздняя ошибка старого выбора не откатывает более новый выбор.
    if (seq !== selectAccountSeq) return;
    if (state.config.selected_account === i) state.config.selected_account = previous;
    error.value = stripMinecraftFormatting(String(e));
  }
}
</script>

<template>
  <section class="card">
    <div class="section-head">
      <div>
        <div class="section-kicker">Профиль</div>
        <h2>Аккаунты</h2>
        <p class="card-subtitle">Нажми на аккаунт, чтобы сделать его активным.</p>
      </div>
      <span class="count-pill">{{ state.config.accounts.length }}</span>
    </div>

    <div class="account-list" v-if="state.config.accounts.length">
      <article
        class="account-row"
        :class="{ selected: i === state.config.selected_account }"
        v-for="(a, i) in state.config.accounts"
        :key="`${a.type}-${a.username}-${i}`"
        tabindex="0"
        :aria-pressed="i === state.config.selected_account"
        :aria-label="`Выбрать аккаунт ${stripMinecraftFormatting(a.username)}`"
        @click="selectAccount(i)"
        @keydown.enter.self.prevent="selectAccount(i)"
        @keydown.space.self.prevent="selectAccount(i)"
      >
        <AccountAvatar class="account-avatar" :account="a" />
        <div class="account-info">
          <strong>{{ stripMinecraftFormatting(a.username) }}</strong>
          <span>{{ a.type }}</span>
        </div>
        <span class="badge" v-if="i === state.config.selected_account">Выбран</span>
        <button class="btn danger" type="button" :disabled="busy" @click.stop="removeAccount(i)">Удалить</button>
      </article>
    </div>
    <div class="empty-state" v-else>Аккаунтов пока нет. Добавь первый ниже.</div>
  </section>

  <section class="card">
    <div class="section-head">
      <div>
        <div class="section-kicker">Авторизация</div>
        <h2>Добавить аккаунт</h2>
        <p class="card-subtitle">{{ activeMode.hint }}</p>
      </div>
    </div>

    <div class="segmented">
      <button
        v-for="m in modes"
        :key="m.value"
        type="button"
        :class="{ active: mode === m.value }"
        :aria-pressed="mode === m.value"
        @click="mode = m.value"
      >
        {{ m.label }}
      </button>
    </div>

    <div class="form-grid" v-if="mode !== 'microsoft'">
      <label class="field">
        Имя пользователя
        <input type="text" v-model="username" placeholder="Ник / логин" autocomplete="username" @keyup.enter="submit" />
      </label>
      <label class="field" v-if="mode !== 'offline'">
        Пароль
        <input type="password" v-model="password" placeholder="••••••••" autocomplete="current-password" @keyup.enter="submit" />
      </label>
    </div>
    <p class="muted" v-else>Для Microsoft нужен настроенный MS_CLIENT_ID в backend.</p>

    <div class="actions-row">
      <button class="btn" type="button" :disabled="!canSubmit" @click="submit">
        {{ busy ? 'Подождите...' : mode === 'microsoft' ? 'Войти через Microsoft' : 'Добавить аккаунт' }}
      </button>
    </div>
    <p class="error-text" v-if="error" role="alert">{{ error }}</p>
  </section>
</template>
