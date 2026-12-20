<script setup>
import { computed, nextTick, ref, watch } from 'vue';
import { installUpdate, later, openDownloadPage, skipVersion, updater } from '../updater.js';
import { stripMinecraftFormatting } from '../minecraftText.js';

const dialogRef = ref(null);
let previousFocus = null;
const percent = computed(() => (updater.total > 0 ? Math.min(100, Math.max(0, Math.round((Math.max(0, updater.done) / updater.total) * 100))) : 0));
const mb = (n) => (Math.max(0, Number(n) || 0) / 1024 / 1024).toFixed(1).replace('.', ',');

watch(() => updater.open && !!updater.info, async (open) => {
  if (open) {
    previousFocus = document.activeElement;
    await nextTick();
    dialogRef.value?.querySelector('button:not([disabled])')?.focus() || dialogRef.value?.focus();
  } else if (previousFocus?.isConnected) {
    previousFocus.focus?.();
    previousFocus = null;
  }
});

function onKey(e) {
  if (e.key === 'Escape' && !updater.installing) { e.preventDefault(); later(); return; }
  if (e.key !== 'Tab') return;
  const items = [...(dialogRef.value?.querySelectorAll('button:not([disabled])') || [])].filter((el) => el.offsetParent !== null);
  if (!items.length) { e.preventDefault(); dialogRef.value?.focus(); return; }
  const first = items[0];
  const last = items[items.length - 1];
  if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
  else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
}
</script>

<template>
  <Teleport to="body">
    <Transition name="xd-dialog">
      <div v-if="updater.open && updater.info" class="xd-dialog-backdrop" @mousedown.self="!updater.installing && later()" @keydown="onKey">
        <div ref="dialogRef" class="xd-dialog update-dialog" role="dialog" aria-modal="true" aria-label="Доступно обновление" aria-describedby="update-notes" tabindex="-1">
          <header class="xd-dialog-head">
            <span class="xd-dialog-mark" aria-hidden="true">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12M7 10l5 5 5-5M5 21h14" /></svg>
            </span>
            <h2>Доступно обновление</h2>
            <button v-if="!updater.installing" class="xd-dialog-x" type="button" aria-label="Закрыть" @click="later"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button>
          </header>

          <div class="update-versions">
            <span class="update-ver old">{{ stripMinecraftFormatting(updater.info.current) }} · Релиз</span>
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14M13 6l6 6-6 6" /></svg>
            <span class="update-ver new">{{ stripMinecraftFormatting(updater.info.version) }}</span>
            <span class="beta-badge">Релиз</span>
            <small v-if="updater.info.size">{{ mb(updater.info.size) }} МБ</small>
          </div>
          <p class="xd-dialog-message" id="update-notes" v-if="updater.info.notes"><span class="beta-badge">Релиз</span> {{ stripMinecraftFormatting(updater.info.notes) }}</p>
          <p class="xd-dialog-message">Обновить лаунчер сейчас? Он скачает обновление для твоей системы, проверит контрольную сумму и установит новую версию. Инстансы, миры и настройки останутся на месте.</p>

          <div class="update-progress" v-if="updater.installing">
            <div class="update-bar"><div :style="{ width: `${percent}%` }"></div></div>
            <span>{{ percent < 100 ? `Скачивание… ${percent}%` : 'Запускаю установщик…' }}</span>
          </div>
          <p class="error-text update-error" v-if="updater.error">{{ stripMinecraftFormatting(updater.error) }}</p>

          <footer class="xd-dialog-actions" v-if="!updater.installing">
            <button class="btn secondary update-skip" type="button" @click="skipVersion">Пропустить версию</button>
            <button class="btn secondary" type="button" @click="later">Позже</button>
            <button v-if="updater.info.installable" class="btn" type="button" @click="installUpdate">Обновить</button>
            <button v-else class="btn" type="button" @click="openDownloadPage">Скачать с сайта</button>
          </footer>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>
