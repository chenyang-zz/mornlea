import {
  BridgeProtocolError,
  type RecordLike,
  type Writable,
  asRecord,
  requireKeys,
  requireBoundedString,
  requireString,
  requireBoolean,
  requireArray,
  requireInteger,
  requireRatio,
} from "./validation";

/** CSS pixels are the only window input to HUD scaling. */
export interface HudViewport {
  readonly width: number;
  readonly height: number;
}

/** Empty slots have zero item and count. Only partially worn tools include durability. */
export interface HudSlot {
  readonly item: number;
  readonly count: number;
  readonly durability?: number;
  readonly name?: string;
  readonly icon?: string;
}

/** The nine slots are in display order. */
export interface HudHotbar {
  readonly slots: readonly HudSlot[];
  readonly selectedIndex: number;
}

export interface HudHealth {
  readonly value: number;
}

/** Each icon represents two points. Zero armor hides the entire row. */
export interface HudArmor {
  readonly points: number;
}

export interface HudHunger {
  readonly value: number;
  readonly saturationZero: boolean;
}

export interface HudOxygen {
  readonly value: number;
}

/** The host always supplies progress. The active flag controls visibility. */
export interface HudEating {
  readonly active: boolean;
  readonly progress: number;
}

/** The host owns the 40-tick visibility window. */
export interface HudPopup {
  readonly text: string;
}

/** Empty lines occupy a slot in display order. */
export interface HudChat {
  readonly lines: readonly string[];
}

/** Missing optional sections are hidden until confirmed or visible. CSS owns layout. */
export interface HudState {
  readonly viewport: HudViewport;
  readonly hotbar?: HudHotbar;
  readonly health?: HudHealth;
  readonly armor?: HudArmor;
  readonly hunger?: HudHunger;
  readonly oxygen?: HudOxygen;
  readonly eating: HudEating;
  readonly popup?: HudPopup;
  readonly chat?: HudChat;
  readonly marker?: boolean;
  readonly crosshair?: boolean;
  readonly containerOpen?: boolean;
}

const HOTBAR_SLOTS = 9;
const SELECTED_INDEX_MAX = HOTBAR_SLOTS - 1;
const MAX_ITEM_ID = 65535;
const MAX_STACK_COUNT = 64;
const MAX_HEALTH = 20;
const MAX_ARMOR = 20;
const MAX_HUNGER = 20;
const MAX_OXYGEN_TICKS = 300;
const MAX_CHAT_LINES = 6;
const MAX_CHAT_RUNES = 32;
const MAX_POPUP_RUNES = 32;
/** The host supplies unsigned 32-bit viewport dimensions. */
const MAX_VIEWPORT_SIDE = 4294967295;

function parseHudViewport(raw: unknown, context: string): HudViewport {
  const record = asRecord(raw, context);
  requireKeys(record, ["width", "height"], context);
  return {
    width: requireInteger(record, "width", 0, MAX_VIEWPORT_SIDE, context),
    height: requireInteger(record, "height", 0, MAX_VIEWPORT_SIDE, context),
  };
}

export function parseHudSlot(raw: unknown, context: string): HudSlot {
  const record = asRecord(raw, context);
  // Durability is optional. Other unrecognized keys still fail validation.
  requireKeys(record, ["item", "count"], context, ["durability", "name", "icon"]);
  const slot: Writable<HudSlot> = {
    item: requireInteger(record, "item", 0, MAX_ITEM_ID, context),
    count: requireInteger(record, "count", 0, MAX_STACK_COUNT, context),
  };
  if ("durability" in record) {
    slot.durability = requireRatio(record, "durability", context);
  }
  if ("name" in record) slot.name = requireString(record,"name",64,context);
  if ("icon" in record) {
    const icon = requireString(record,"icon",65536,context);
    if (!/^data:image\/png;base64,[A-Za-z0-9+/]+={0,2}$/.test(icon)) throw new BridgeProtocolError("非法物品图像");
    slot.icon = icon;
  }
  return slot;
}

function parseHudHotbar(raw: unknown, context: string): HudHotbar {
  const record = asRecord(raw, context);
  requireKeys(record, ["slots", "selectedIndex"], context);
  const slots = requireArray(record, "slots", context);
  if (slots.length !== HOTBAR_SLOTS) {
    throw new BridgeProtocolError(`桥协议 ${context}.slots 必须恰为 ${HOTBAR_SLOTS} 格`);
  }
  return {
    slots: slots.map((slot, index) => parseHudSlot(slot, `${context}.slots[${index}]`)),
    selectedIndex: requireInteger(record, "selectedIndex", 0, SELECTED_INDEX_MAX, context),
  };
}

/** Progress remains present even when the bar is hidden. */
function parseHudEating(raw: unknown, context: string): HudEating {
  const record = asRecord(raw, context);
  requireKeys(record, ["active", "progress"], context);
  return {
    active: requireBoolean(record, "active", context),
    progress: requireRatio(record, "progress", context),
  };
}

/** Decode each present section before publishing a complete HUD. */
export function parseHud(record: RecordLike): HudState {
  requireKeys(
    record,
    ["viewport", "eating"],
    "hud",
    [
      "hotbar",
      "health",
      "armor",
      "hunger",
      "oxygen",
      "popup",
      "chat",
      "marker",
      "crosshair",
      "containerOpen",
    ],
  );
  const hud: Writable<HudState> = {
    viewport: parseHudViewport(record.viewport, "hud.viewport"),
    eating: parseHudEating(record.eating, "hud.eating"),
  };
  if ("hotbar" in record) {
    hud.hotbar = parseHudHotbar(asRecord(record.hotbar, "hud.hotbar"), "hud.hotbar");
  }
  if ("health" in record) {
    const health = asRecord(record.health, "hud.health");
    requireKeys(health, ["value"], "hud.health");
    hud.health = { value: requireInteger(health, "value", 0, MAX_HEALTH, "hud.health") };
  }
  if ("armor" in record) {
    const armor = asRecord(record.armor, "hud.armor");
    requireKeys(armor, ["points"], "hud.armor");
    hud.armor = { points: requireInteger(armor, "points", 0, MAX_ARMOR, "hud.armor") };
  }
  if ("hunger" in record) {
    const hunger = asRecord(record.hunger, "hud.hunger");
    requireKeys(hunger, ["value", "saturationZero"], "hud.hunger");
    hud.hunger = {
      value: requireInteger(hunger, "value", 0, MAX_HUNGER, "hud.hunger"),
      saturationZero: requireBoolean(hunger, "saturationZero", "hud.hunger"),
    };
  }
  if ("oxygen" in record) {
    const oxygen = asRecord(record.oxygen, "hud.oxygen");
    requireKeys(oxygen, ["value"], "hud.oxygen");
    hud.oxygen = { value: requireInteger(oxygen, "value", 0, MAX_OXYGEN_TICKS, "hud.oxygen") };
  }
  if ("popup" in record) {
    const popup = asRecord(record.popup, "hud.popup");
    requireKeys(popup, ["text"], "hud.popup");
    hud.popup = { text: requireString(popup, "text", MAX_POPUP_RUNES, "hud.popup") };
  }
  if ("chat" in record) {
    const chat = asRecord(record.chat, "hud.chat");
    requireKeys(chat, ["lines"], "hud.chat");
    const lines = requireArray(chat, "lines", "hud.chat");
    if (lines.length > MAX_CHAT_LINES) {
      throw new BridgeProtocolError(`桥协议 hud.chat.lines 超过 ${MAX_CHAT_LINES} 行上界`);
    }
    hud.chat = {
      lines: lines.map((line, index) =>
        requireBoundedString(line, MAX_CHAT_RUNES, `hud.chat.lines[${index}]`),
      ),
    };
  }
  if ("marker" in record) {
    hud.marker = requireBoolean(record, "marker", "hud");
  }
  if ("crosshair" in record) {
    hud.crosshair = requireBoolean(record, "crosshair", "hud");
  }
  if ("containerOpen" in record) {
    hud.containerOpen = requireBoolean(record, "containerOpen", "hud");
  }
  return hud;
}
