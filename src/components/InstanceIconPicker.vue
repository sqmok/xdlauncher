<script setup>
import { computed } from 'vue';
import InstanceIcon from './InstanceIcon.vue';
import { instanceIcons, normalizeInstanceIconId } from '../instanceIcons.js';

const props = defineProps({ modelValue: { type: String, default: 'grass-block' } });
const emit = defineEmits(['update:modelValue']);
const selectedId = computed(() => (
  /^(data:image\/|https?:\/\/)/.test(props.modelValue || '')
    ? ''
    : normalizeInstanceIconId(props.modelValue)
));
</script>

<template>
  <div class="emoji-picker" role="radiogroup" aria-label="Выбор реалистичной иконки">
    <button
      v-for="item in instanceIcons"
      :key="item.id"
      type="button"
      class="emoji-option"
      :class="{ selected: selectedId === item.id }"
      role="radio"
      :aria-checked="selectedId === item.id"
      :title="item.label"
      @click="emit('update:modelValue', item.id)"
    >
      <InstanceIcon :icon="item.id" :size="44" />
      <span>{{ item.label }}</span>
    </button>
  </div>
</template>
