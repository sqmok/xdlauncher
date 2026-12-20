import { reactive } from 'vue';
import { stripMinecraftFormatting } from './minecraftText.js';

export const dialogState = reactive({
  id: 0,
  open: false,
  kind: 'confirm',
  title: '',
  message: '',
  value: '',
  placeholder: '',
  confirmText: 'OK',
  cancelText: 'Отмена',
  danger: false,
  resolve: null,
});

const queue = [];
let activating = false;

function activateNext() {
  if (dialogState.resolve || activating || !queue.length) return;
  activating = true;
  const { options, resolve } = queue.shift();
  dialogState.kind = options.kind || 'confirm';
  dialogState.title = stripMinecraftFormatting(options.title || '');
  dialogState.message = stripMinecraftFormatting(options.message || '');
  dialogState.value = stripMinecraftFormatting(options.value ?? '');
  dialogState.placeholder = stripMinecraftFormatting(options.placeholder || '');
  dialogState.confirmText = stripMinecraftFormatting(options.confirmText || (dialogState.kind === 'alert' ? 'Понятно' : dialogState.kind === 'prompt' ? 'Сохранить' : 'Подтвердить'));
  dialogState.cancelText = stripMinecraftFormatting(options.cancelText || 'Отмена');
  dialogState.danger = !!options.danger;
  dialogState.resolve = resolve;
  dialogState.id += 1;
  dialogState.open = true;
  activating = false;
}

function openDialog(options) {
  return new Promise((resolve) => {
    queue.push({ options, resolve });
    activateNext();
  });
}

export function confirmDialog(message, options = {}) {
  return openDialog({ kind: 'confirm', title: options.title || 'Подтверждение', message, ...options });
}

export function promptDialog(message, defaultValue = '', options = {}) {
  return openDialog({ kind: 'prompt', title: options.title || 'Введите значение', message, value: defaultValue, ...options });
}

export function alertDialog(message, options = {}) {
  return openDialog({ kind: 'alert', title: options.title || 'xd launcher', message, ...options });
}

export function finishDialog(confirmed, expectedId = null) {
  // Завершение относится к конкретному диалогу: запоздалый второй клик
  // двойного клика не должен подтвердить следующий диалог из очереди.
  if (expectedId !== null && expectedId !== dialogState.id) return;
  const resolve = dialogState.resolve;
  if (!resolve) return;
  const kind = dialogState.kind;
  const value = dialogState.value;
  dialogState.open = false;
  dialogState.resolve = null;
  if (kind === 'prompt') resolve(confirmed ? value : null);
  else resolve(confirmed);
  // Небольшая пауза перед следующим диалогом, чтобы второй клик двойного
  // клика успел пройти мимо, а не попал по новой кнопке подтверждения.
  if (queue.length) setTimeout(activateNext, 320);
}
