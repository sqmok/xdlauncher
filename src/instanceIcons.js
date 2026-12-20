const imageModules = import.meta.glob('./assets/instance-icons/*.png', { eager: true, import: 'default' });
const imageById = Object.fromEntries(
  Object.entries(imageModules).map(([path, src]) => [path.split('/').pop().replace(/\.png$/, ''), src]),
);

const definitions = [
  ['grass-block', 'Блок травы', 112], ['tnt', 'Динамит', 2], ['creeper', 'Крипер', 126], ['chest', 'Сундук', 32],
  ['crafting-table', 'Верстак', 28], ['furnace', 'Печь', 20], ['enchanting-table', 'Стол зачарования', 265], ['ender-chest', 'Эндер-сундук', 275],
  ['command-block', 'Командный блок', 190], ['redstone-block', 'Редстоун-блок', 0], ['slime-block', 'Блок слизи', 122], ['sticky-piston', 'Липкий поршень', 96],
  ['sword', 'Меч', 222], ['pickaxe', 'Кирка', 36], ['beacon', 'Маяк', 192], ['lantern', 'Фонарь', 42],
  ['campfire', 'Костёр', 24], ['bookshelf', 'Книжная полка', 28], ['cake', 'Торт', 335], ['backpack', 'Рюкзак', 28],
  ['brown-bear', 'Медведь', 28], ['blue-shark', 'Синяя акула', 205], ['cogwheel', 'Шестерня', 222], ['cooking-pot', 'Котелок', 20],
  ['couch', 'Диван', 350], ['ender-dragon', 'Эндер-дракон', 275], ['engine', 'Двигатель', 222], ['fabric', 'Fabric', 42],
  ['forge', 'Forge', 24], ['gizmo', 'Гаджет', 190], ['globe', 'Глобус', 205], ['moobloom', 'Цветочная корова', 330],
  ['mr-pack', 'Модпак', 145], ['neoforge', 'NeoForge', 28], ['orb', 'Сфера', 265], ['oxygen-distributor', 'Кислород', 192],
  ['pancakes', 'Блинчики', 38], ['poke-ball', 'Покебол', 0], ['quilt', 'Quilt', 265], ['sculk-sensor', 'Скалк-сенсор', 190],
  ['skeleton', 'Скелет', 222], ['skillet', 'Сковорода', 222], ['space-helmet', 'Космический шлем', 222], ['terminal', 'Терминал', 150],
  ['tiny-potato', 'Крошечная картофелина', 38], ['tire', 'Шина', 222], ['wrench-rinth', 'Ключ Rinth', 145], ['wrench', 'Гаечный ключ', 222],
  ['zombie', 'Зомби', 130],
];

export const instanceIcons = definitions.map(([id, label, hue]) => ({
  id,
  label,
  src: imageById[id],
  background: `linear-gradient(145deg, hsl(${hue} 78% 64%), hsl(${hue} 72% 36%))`,
}));

const byId = new Map(instanceIcons.map((icon) => [icon.id, icon]));
const legacyIconIds = {
  grass: 'grass-block', diamond: 'orb', emerald: 'slime-block', heart: 'cake', shield: 'command-block',
  crown: 'beacon', star: 'orb', moon: 'ender-dragon', sun: 'lantern', flame: 'campfire',
  snow: 'space-helmet', leaf: 'moobloom', potion: 'enchanting-table', rocket: 'space-helmet',
  planet: 'globe', ghost: 'skeleton', castle: 'command-block', eye: 'sculk-sensor', compass: 'globe', book: 'bookshelf',
};

export function normalizeInstanceIconId(icon) {
  if (byId.has(icon)) return icon;
  return legacyIconIds[icon] || 'grass-block';
}

export function getInstanceIcon(icon) {
  return byId.get(normalizeInstanceIconId(icon));
}
