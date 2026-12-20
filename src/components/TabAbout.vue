<script setup>
import { computed, onMounted, ref } from 'vue';
import { state, api } from '../api.js';
import brandPhoto from '../assets/xdlanchart.jpg';
import { checkForUpdate, setAutoCheck, updater } from '../updater.js';
import { stripMinecraftFormatting } from '../minecraftText.js';

const update = computed(() => updater.info);
const checking = computed(() => updater.checking);

const folderError = ref('');
function check(manual = false) { return checkForUpdate({ silent: !manual }); }
function openDialog() { updater.error = ''; updater.open = true; }

async function openFolder() {
  folderError.value = '';
  try { await api.openFolder(null); }
  catch (e) { folderError.value = stripMinecraftFormatting(String(e)); }
}

onMounted(() => check(false));
</script>

<template>
  <section class="card about-hero">
    <div class="brand-mark"><img :src="brandPhoto" alt="xd launcher" /></div>
    <div>
      <div class="eyebrow">О лаунчере</div>
      <h1>xd launcher</h1>
      <p class="card-subtitle">Портативный Minecraft-лаунчер на Rust, Tauri и Vue. Конфиг и файлы лежат в ~/.xdlauncher.</p>
      <div class="hero-meta">
        <span class="pill">Версия {{ state.launcherVersion || '—' }} · Релиз</span>
        <span class="pill">Rust + Tauri + Vue</span>
      </div>
    </div>
  </section>

  <section class="feature-grid">
    <article class="feature-card">
      <strong>Быстрый backend</strong>
      <span>Rust отвечает за установку версий, Java, аккаунты и запуск игры.</span>
    </article>
    <article class="feature-card">
      <strong>Лёгкий интерфейс</strong>
      <span>Tauri и Vue дают компактный exe без тяжёлого Electron.</span>
    </article>
    <article class="feature-card">
      <strong>Локальные данные</strong>
      <span>Настройки, версии и моды хранятся в папке .xdlauncher.</span>
    </article>
  </section>

  <section class="card">
    <div class="section-head">
      <div>
        <div class="section-kicker">Обновления</div>
        <h2>Проверка версии</h2>
      </div>
      <span class="count-pill">{{ checking ? 'проверка' : 'готово' }}</span>
    </div>
    <p class="muted" v-if="checking">Проверяем обновления...</p>
    <template v-else-if="update">
      <p class="ok-text" v-if="!update.error && update.available">Доступна версия {{ stripMinecraftFormatting(update.version) }} <span class="beta-badge">Релиз</span> (у тебя {{ stripMinecraftFormatting(update.current) }} · Релиз)</p>
      <p class="muted" v-else-if="!update.error && update.version">Стоит последняя версия {{ stripMinecraftFormatting(update.current) }} · Релиз.</p>
      <p class="muted" v-else-if="!update.error">Обновлений не найдено или сервис недоступен.</p>
      <p class="muted" v-if="update.notes"><span class="beta-badge">Релиз</span> {{ stripMinecraftFormatting(update.notes) }}</p>
      <p class="error-text" v-if="update.error" role="alert">{{ stripMinecraftFormatting(update.error) }}</p>
    </template>
    <p class="muted" v-else>Не удалось проверить обновления.</p>
    <p class="error-text" v-if="folderError" role="alert">{{ folderError }}</p>
    <label class="update-auto">
      <input type="checkbox" :checked="updater.autoCheck" @change="setAutoCheck($event.target.checked)" />
      <span>Проверять обновления при запуске и спрашивать, обновлять ли лаунчер</span>
    </label>
    <div class="actions-row">
      <button v-if="update?.available" class="btn" type="button" @click="openDialog">Обновить до {{ stripMinecraftFormatting(update.version) }}</button>
      <button class="btn" :class="{ secondary: update?.available }" type="button" :disabled="checking" @click="check(true)">Проверить ещё раз</button>
      <button class="btn secondary" type="button" @click="openFolder">Папка лаунчера</button>
    </div>
  </section>
</template>
