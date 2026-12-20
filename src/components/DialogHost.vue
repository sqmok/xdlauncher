<script setup>
import { nextTick, ref, watch } from 'vue';
import { dialogState, finishDialog } from '../dialog.js';

const dialogRef = ref(null);
const inputRef = ref(null);
const confirmRef = ref(null);
let previousFocus = null;

watch(() => dialogState.open, async (open) => {
  if (!open) {
    if (previousFocus?.isConnected) previousFocus.focus?.();
    previousFocus = null;
    return;
  }
  previousFocus = document.activeElement;
  await nextTick();
  if (dialogState.kind === 'prompt' && inputRef.value) {
    inputRef.value.focus();
    inputRef.value.select();
  } else if (confirmRef.value) {
    confirmRef.value.focus();
  }
});

function cancel(event) {
  if (event?.detail > 1) return;
  finishDialog(false, dialogState.id);
}
function confirm(event) {
  if (event?.detail > 1) return;
  if (dialogState.kind === 'prompt' && !String(dialogState.value || '').trim()) return;
  finishDialog(true, dialogState.id);
}
function onKeydown(event) {
  if (!dialogState.open) return;
  if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); if (!event.repeat) cancel(); return; }
  if (event.key === 'Tab') {
    const items = [...(dialogRef.value?.querySelectorAll('button:not([disabled]), input:not([disabled])') || [])].filter((el) => el.offsetParent !== null);
    if (!items.length) { event.preventDefault(); dialogRef.value?.focus(); return; }
    const first = items[0];
    const last = items[items.length - 1];
    if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
    else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
    return;
  }
  if (event.key !== 'Enter' || event.repeat) return;
  if (event.target.closest?.('button, input, textarea, select, [contenteditable]')) return;
  event.preventDefault();
  confirm();
}
</script>

<template>
  <Teleport to="body">
    <Transition name="xd-dialog">
      <div v-if="dialogState.open" class="xd-dialog-backdrop" @mousedown.self="cancel" @keydown="onKeydown">
        <div ref="dialogRef" class="xd-dialog" :class="{ danger: dialogState.danger }" role="dialog" aria-modal="true" :aria-label="dialogState.title" aria-describedby="xd-dialog-message" tabindex="-1">
          <header class="xd-dialog-head">
            <span class="xd-dialog-mark" aria-hidden="true">
              <svg v-if="dialogState.danger" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 9v4M12 17h.01M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z"/></svg>
              <svg v-else-if="dialogState.kind === 'prompt'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z"/></svg>
              <svg v-else viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18M12 8v5M12 16h.01"/></svg>
            </span>
            <h2>{{ dialogState.title }}</h2>
            <button class="xd-dialog-x" type="button" aria-label="Закрыть" @click="cancel"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button>
          </header>
          <p class="xd-dialog-message" id="xd-dialog-message">{{ dialogState.message }}</p>
          <input
            v-if="dialogState.kind === 'prompt'"
            ref="inputRef"
            class="xd-dialog-input"
            type="text"
            v-model="dialogState.value"
            :placeholder="dialogState.placeholder"
            :aria-label="dialogState.title"
            @keydown.enter.prevent="confirm"
          />
          <footer class="xd-dialog-actions">
            <button v-if="dialogState.kind !== 'alert'" class="btn secondary" type="button" @click="cancel">{{ dialogState.cancelText }}</button>
            <button ref="confirmRef" class="btn" :class="{ danger: dialogState.danger }" type="button" @click="confirm">{{ dialogState.confirmText }}</button>
          </footer>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>
