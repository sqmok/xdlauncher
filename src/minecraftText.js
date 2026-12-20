export function stripMinecraftFormatting(value) {
  return String(value ?? '').replace(/§[0-9a-fk-orx]?/gi, '');
}
