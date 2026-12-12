import { parseGame, validateGameAction, type GameState, type GameAction } from "./game";
import {
  BridgeProtocolError,
  type RecordLike,
  type Writable,
  asRecord,
  requireKeys,
  requireString,
  requireBoolean,
  requireEnum,
  requireArray,
  requireVolume,
  requireInteger,
  requireSingleLine,
} from "./validation";
import { parseHud, type HudState } from "./hud";

export { BridgeProtocolError } from "./validation";
export { parseHudSlot } from "./hud";
export type {
  HudViewport,
  HudSlot,
  HudHotbar,
  HudHealth,
  HudArmor,
  HudHunger,
  HudOxygen,
  HudEating,
  HudPopup,
  HudChat,
  HudState,
} from "./hud";

/** The host injects state through `window.mornlea.onState` and drains versioned
// events through WebKit. Tests check the manual guards against schema.json. */
export type Phase = "game" | "menu" | "starting" | "loading" | "settings" | "paused";

/** Keep these IDs aligned with the host menu actions and Rust UI constants. */
export type MenuActionId =
  | "enter-game"
  | "multiplayer"
  | "open-settings"
  | "quit"
  | "settings-save"
  | "settings-cancel"
  | "settings-back"
  | "pause-back"
  | "pause-quit-to-menu";

export type WindowSize = "640x360" | "960x540" | "1280x720";

export type SettingsField = "audioVolume" | "texturePackPath" | "windowSize";

export type DebugRowKind = "readout" | "section" | "param";

export type DebugEditOp =
  | "select-next"
  | "select-prev"
  | "enter-edit"
  | "edit-value"
  | "confirm"
  | "cancel"
  | "close";

export interface MenuButton {
  readonly id: MenuActionId;
  readonly label: string;
  readonly enabled: boolean;
}

export interface MenuState {
  readonly title: string;
  readonly version: string;
  readonly error: string;
  readonly buttons: readonly MenuButton[];
}

export interface SettingsValues {
  readonly audioVolume: number;
  readonly texturePackPath: string;
  readonly windowSize: WindowSize;
}

export interface SettingsState {
  readonly draft: SettingsValues;
  readonly saved: SettingsValues;
  readonly dirty: boolean;
  readonly status: string;
  readonly error: string;
}

export interface PauseState {
  readonly remote: boolean;
}

/** The host counts ready chunk columns against the headless loading target. */
export interface LoadingState {
  readonly loaded: number;
  readonly total: number;
  /** Monotonic estimate available once the mesher begins reporting progress. */
  readonly meshed?: number;
  /** Target columns multiplied by sections per chunk. */
  readonly meshTotal?: number;
}

export interface DebugRow {
  readonly label: string;
  readonly value: string;
  readonly kind: DebugRowKind;
  /** Only editable rows have a full-precision seed. Its fallback is the displayed value. */
  readonly editValue?: string;
  readonly readonly: boolean;
  readonly selected: boolean;
  readonly editing: boolean;
}

export interface DebugState {
  readonly visible: boolean;
  readonly mode: string;
  readonly rows: readonly DebugRow[];
}

export interface UIState {
  readonly phase: Phase;
  readonly menu?: MenuState;
  readonly settings?: SettingsState;
  readonly pause?: PauseState;
  readonly loading?: LoadingState;
  readonly debug?: DebugState;
  readonly hud?: HudState;
  readonly game?: GameState;
}

export interface ActionEvent {
  readonly type: "action";
  readonly id: MenuActionId;
}

/** The field determines the payload type. */
export type SettingsChangeEvent =
  | { readonly type: "settings-change"; readonly field: "audioVolume"; readonly value: number }
  | { readonly type: "settings-change"; readonly field: "texturePackPath"; readonly value: string }
  | { readonly type: "settings-change"; readonly field: "windowSize"; readonly value: WindowSize };

/** Only edit-value and confirm include text. */
export type DebugEditEvent =
  | {
      readonly type: "debug-edit";
      readonly op: "select-next" | "select-prev" | "enter-edit" | "cancel" | "close";
    }
  | { readonly type: "debug-edit"; readonly op: "edit-value" | "confirm"; readonly value: string };

export type UplinkEvent = ActionEvent | SettingsChangeEvent | DebugEditEvent | GameAction;

export interface UplinkEnvelope {
  readonly v: 1;
  readonly events: readonly UplinkEvent[];
}

/** Matches the WebKit message handler. */
export interface EventSink {
  postMessage(message: unknown): void;
}

/** The Rust host calls this single entry point. */
export interface MornleaHostApi {
  onState(raw: unknown): void;
}

/** Tests may supply a plain object in place of Window. */
export interface MornleaHostTarget {
  mornlea?: MornleaHostApi;
}

declare global {
  interface Window {
    mornlea?: MornleaHostApi;
    webkit?: { messageHandlers: { mornlea?: EventSink } };
  }
}

/** These limits and enumerations match schema.json. */const PHASES: readonly Phase[] = ["game", "menu", "starting", "loading", "settings", "paused"];
const MENU_ACTIONS: readonly MenuActionId[] = [
  "enter-game",
  "multiplayer",
  "open-settings",
  "quit",
  "settings-save",
  "settings-cancel",
  "settings-back",
  "pause-back",
  "pause-quit-to-menu",
];
const WINDOW_SIZES: readonly WindowSize[] = ["640x360", "960x540", "1280x720"];
const DEBUG_ROW_KINDS: readonly DebugRowKind[] = ["readout", "section", "param"];
const MAX_MENU_BUTTONS = 8;
const MAX_DEBUG_ROWS = 64;
const MAX_EVENTS_PER_BATCH = 64;
const MAX_TITLE = 128;
const MAX_LABEL = 64;
const MAX_VERSION = 64;
const MAX_MESSAGE = 256;
const MAX_PATH = 1024;
const MAX_DEBUG_SIDE = 24;
const MAX_MODE = 64;
/** Maximum length of the initial value in an editable debug row. */
const MAX_DEBUG_SEED = 64;
/** Loading counts must remain exactly representable in JavaScript. */
const MAX_LOADING_COUNT = Number.MAX_SAFE_INTEGER;

function parseMenuButton(raw: unknown, context: string): MenuButton {
  const record = asRecord(raw, context);
  requireKeys(record, ["id", "label", "enabled"], context);
  return {
    id: requireEnum(record, "id", MENU_ACTIONS, context),
    label: requireString(record, "label", MAX_LABEL, context),
    enabled: requireBoolean(record, "enabled", context),
  };
}

function parseMenu(record: RecordLike): MenuState {
  requireKeys(record, ["title", "version", "error", "buttons"], "menu");
  const buttons = requireArray(record, "buttons", "menu");
  if (buttons.length > MAX_MENU_BUTTONS) {
    throw new BridgeProtocolError(`桥协议 menu.buttons 超过 ${MAX_MENU_BUTTONS} 个上界`);
  }
  return {
    title: requireString(record, "title", MAX_TITLE, "menu"),
    version: requireString(record, "version", MAX_VERSION, "menu"),
    error: requireString(record, "error", MAX_MESSAGE, "menu"),
    buttons: buttons.map((button, index) => parseMenuButton(button, `menu.buttons[${index}]`)),
  };
}

function parseSettingsValues(raw: unknown, context: string): SettingsValues {
  const record = asRecord(raw, context);
  requireKeys(record, ["audioVolume", "texturePackPath", "windowSize"], context);
  return {
    audioVolume: requireVolume(record, "audioVolume", context),
    texturePackPath: requireSingleLine(
      requireString(record, "texturePackPath", MAX_PATH, context),
      context,
    ),
    windowSize: requireEnum(record, "windowSize", WINDOW_SIZES, context),
  };
}

function parseSettings(record: RecordLike): SettingsState {
  requireKeys(record, ["draft", "saved", "dirty", "status", "error"], "settings");
  return {
    draft: parseSettingsValues(record.draft, "settings.draft"),
    saved: parseSettingsValues(record.saved, "settings.saved"),
    dirty: requireBoolean(record, "dirty", "settings"),
    status: requireString(record, "status", MAX_MESSAGE, "settings"),
    error: requireString(record, "error", MAX_MESSAGE, "settings"),
  };
}

function parseDebugRow(raw: unknown, context: string): DebugRow {
  const record = asRecord(raw, context);
  // An optional seed must be a bounded single line.
  requireKeys(
    record,
    ["label", "value", "kind", "readonly", "selected", "editing"],
    context,
    ["editValue"],
  );
  const row: DebugRow = {
    label: requireString(record, "label", MAX_DEBUG_SIDE, context),
    value: requireString(record, "value", MAX_DEBUG_SIDE, context),
    kind: requireEnum(record, "kind", DEBUG_ROW_KINDS, context),
    readonly: requireBoolean(record, "readonly", context),
    selected: requireBoolean(record, "selected", context),
    editing: requireBoolean(record, "editing", context),
    editValue:
      "editValue" in record
        ? requireSingleLine(requireString(record, "editValue", MAX_DEBUG_SEED, context), context)
        : undefined,
  };
  // Rust permits editing and selection only on editable rows.
  if (row.readonly && (row.selected || row.editing)) {
    throw new BridgeProtocolError(`桥协议 ${context} readonly 行不得置位 selected/editing`);
  }
  // Read-only rows have no seed.
  if (row.readonly && row.editValue !== undefined) {
    throw new BridgeProtocolError(`桥协议 ${context} readonly 行不得携带 editValue`);
  }
  return row;
}

function parseDebug(record: RecordLike): DebugState {
  requireKeys(record, ["visible", "mode", "rows"], "debug");
  const rows = requireArray(record, "rows", "debug");
  if (rows.length > MAX_DEBUG_ROWS) {
    throw new BridgeProtocolError(`桥协议 debug.rows 超过 ${MAX_DEBUG_ROWS} 行上界`);
  }
  return {
    visible: requireBoolean(record, "visible", "debug"),
    mode: requireString(record, "mode", MAX_MODE, "debug"),
    rows: rows.map((row, index) => parseDebugRow(row, `debug.rows[${index}]`)),
  };
}

function parsePause(record: RecordLike): PauseState {
  requireKeys(record, ["remote"], "pause");
  return { remote: requireBoolean(record, "remote", "pause") };
}

/** Loaded columns and target columns use different lower bounds. */
/** Validate the optional mesh counts independently. */
function parseLoading(record: RecordLike): LoadingState {
  requireKeys(record, ["loaded", "total"], "loading", ["meshed", "meshTotal"]);
  const loading: Writable<LoadingState> = {
    loaded: requireInteger(record, "loaded", 0, MAX_LOADING_COUNT, "loading"),
    total: requireInteger(record, "total", 1, MAX_LOADING_COUNT, "loading"),
  };
  if ("meshed" in record) {
    loading.meshed = requireInteger(record, "meshed", 0, MAX_LOADING_COUNT, "loading");
  }
  if ("meshTotal" in record) {
    loading.meshTotal = requireInteger(record, "meshTotal", 1, MAX_LOADING_COUNT, "loading");
  }
  return loading;
}

/** Reject the entire update if any section fails validation. */
export function parseState(raw: unknown): UIState {
  const state = asRecord(raw, "uiState");
  requireKeys(state, ["phase", "menu", "settings", "pause", "loading", "debug", "hud", "game"], "uiState");
  return {
    phase: requireEnum(state, "phase", PHASES, "uiState"),
    menu: state.menu === undefined ? undefined : parseMenu(asRecord(state.menu, "menu")),
    settings:
      state.settings === undefined ? undefined : parseSettings(asRecord(state.settings, "settings")),
    pause: state.pause === undefined ? undefined : parsePause(asRecord(state.pause, "pause")),
    loading:
      state.loading === undefined ? undefined : parseLoading(asRecord(state.loading, "loading")),
    debug: state.debug === undefined ? undefined : parseDebug(asRecord(state.debug, "debug")),
    game: state.game === undefined ? undefined : parseGame(state.game),
    hud: state.hud === undefined ? undefined : parseHud(asRecord(state.hud, "hud")),
  };
}

/** The host accepts only nonempty batches within the event limit. */
export function createEnvelope(events: readonly UplinkEvent[]): UplinkEnvelope {
  if (events.length === 0) {
    throw new BridgeProtocolError("上行事件批为空，不构成可发送信封");
  }
  if (events.length > MAX_EVENTS_PER_BATCH) {
    throw new BridgeProtocolError(`上行事件批超过 ${MAX_EVENTS_PER_BATCH} 条上界`);
  }
  for (const event of events) { if (event.type === "game-action") validateGameAction(event); }
  return { v: 1, events: [...events] };
}

/** Late subscribers receive the most recent validated state immediately. */
export class BridgeClient {
  private latestState: UIState | null = null;
  private readonly listeners = new Set<(state: UIState) => void>();

  constructor(private readonly sink: EventSink | null) {}

  get latest(): UIState | null {
    return this.latestState;
  }

  handleState(raw: unknown): void {
    const state = parseState(raw);
    this.latestState = state;
    // Unsubscribing inside a callback must leave this dispatch intact.
    for (const listener of [...this.listeners]) {
      listener(state);
    }
  }

  subscribe(listener: (state: UIState) => void): () => void {
    this.listeners.add(listener);
    const latest = this.latestState;
    if (latest !== null) {
      listener(latest);
    }
    return () => {
      this.listeners.delete(listener);
    };
  }

  /** A preview without a host has no event sink. */
  send(event: UplinkEvent): void {
    this.sink?.postMessage(createEnvelope([event]));
  }
}

/** Browsers and tests may run without WebKit. */
function resolveDefaultSink(): EventSink | null {
  if (typeof window === "undefined") {
    return null;
  }
  return window.webkit?.messageHandlers.mornlea ?? null;
}

/** Install the host callback on the supplied window. */
export function installMornleaGlobal(bridge: BridgeClient, target: MornleaHostTarget = window): void {
  target.mornlea = {
    onState: (raw: unknown) => {
      bridge.handleState(raw);
    },
  };
}

/** Resolve the WebKit sink once when the application loads. */
export const bridge: BridgeClient = new BridgeClient(resolveDefaultSink());
