import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { mountDictionary, refreshDictFromLast } from "./dictionary.ts";
import { mountHistory, refreshHistory } from "./history.ts";
import { comboFromKeyboardEvent, formatHotkey, modifierTokens } from "./format.ts";

type AppStatus = "idle" | "recording" | "transcribing";

let keptRecordingLimit = 180;

type Settings = {
  hotkey: string;
  paste_enabled: boolean;
  paste_only_original_field: boolean;
  strip_fillers: boolean;
  ptt_enabled: boolean;
  ptt_key: string;
  ptt_double_tap_lock: boolean;
  microphone_name: string | null;
  model_name: string;
  preload_model: boolean;
  diarization_enabled: boolean;
  diarization_speakers: number;
  diarization_chunked: boolean;
  history_enabled: boolean;
  history_audio: boolean;
  max_recording_seconds: number;
};

type MicrophoneInfo = {
  name: string;
  kind: "builtin" | "bluetooth" | "virtual" | "other" | string;
};

type UiState = {
  status: AppStatus;
  status_label: string;
  settings: Settings;
  recording_wired: boolean;
  engine_ready: boolean;
  engine_error: string | null;
  microphones: MicrophoneInfo[];
  accessibility_trusted: boolean;
  microphone_trusted: boolean;
  app_version: string;
};

type UpdateInfo = {
  current: string;
  latest: string;
  available: boolean;
  url: string;
};

const STATUS_LABEL: Record<AppStatus, string> = {
  idle: "Ожидание",
  recording: "Запись",
  transcribing: "Распознавание",
};

const TOGGLE_LABEL: Record<AppStatus, string> = {
  idle: "Записать",
  recording: "Стоп",
  transcribing: "Распознаём…",
};

let capturingHotkey = false;
let saveTimer: number | undefined;
let toastTimer: number | undefined;
let persistInFlight = false;
let persistQueued = false;
let releaseUrl = "";

function $(selector: string): Element | null {
  return document.querySelector(selector);
}

function setText(selector: string, value: string) {
  const el = $(selector);
  if (el) el.textContent = value;
}

function setCapturing(active: boolean) {
  capturingHotkey = active;
  const button = document.querySelector<HTMLButtonElement>("#hotkey-display");
  if (!button) return;
  button.classList.toggle("capturing", active);
  if (active) {
    button.textContent = "Нажмите…";
    button.focus();
  } else {
    const value = document.querySelector<HTMLInputElement>("#hotkey")?.value ?? "";
    button.textContent = formatHotkey(value);
  }
}

async function startHotkeyCapture() {
  setCapturing(true);
  try {
    await invoke("pause_hotkey");
  } catch {
    /* preview */
  }
}

async function cancelHotkeyCapture() {
  if (!capturingHotkey) return;
  setCapturing(false);
  try {
    await invoke("resume_hotkey");
  } catch {
    /* preview */
  }
}

function paintCapturePreview(event: KeyboardEvent) {
  const button = document.querySelector<HTMLButtonElement>("#hotkey-display");
  if (!button) return;
  const mods = modifierTokens(event);
  button.textContent = mods.length > 0 ? formatHotkey(mods.join("+")) : "Нажмите…";
}

function micOptionLabel(mic: MicrophoneInfo): string {
  if (mic.kind === "bluetooth") return `${mic.name} · Bluetooth`;
  if (mic.kind === "virtual") return `${mic.name} · виртуальный`;
  return mic.name;
}

function fillMicrophones(state: UiState) {
  const select = document.querySelector<HTMLSelectElement>("#microphone_name");
  if (!select) return;
  const current = state.settings.microphone_name ?? "";
  const mics = [...state.microphones];
  if (current && !mics.some((mic) => mic.name === current)) {
    mics.unshift({ name: current, kind: "other" });
  }
  select.replaceChildren();
  for (const mic of mics) {
    const option = document.createElement("option");
    option.value = mic.name;
    option.textContent = micOptionLabel(mic);
    option.dataset.kind = mic.kind;
    select.append(option);
  }
  if (current) select.value = current;
  else if (mics[0]) select.value = mics[0].name;
  updateMicHint();
}

function updateMicHint() {
  const select = document.querySelector<HTMLSelectElement>("#microphone_name");
  const hint = document.querySelector<HTMLElement>("#mic-hint");
  if (!select || !hint) return;
  const kind = select.selectedOptions[0]?.dataset.kind;
  if (kind === "bluetooth") {
    hint.hidden = false;
    hint.textContent = "Наушники могут зависнуть — лучше встроенный микрофон.";
    hint.classList.add("warn");
  } else if (kind === "virtual") {
    hint.hidden = false;
    hint.textContent = "Виртуальный кабель. Лучше встроенный микрофон.";
    hint.classList.add("warn");
  } else {
    hint.hidden = true;
    hint.textContent = "";
    hint.classList.remove("warn");
  }
}

function applyStatus(status: AppStatus, label: string, hotkey?: string) {
  document.body.dataset.status = status;
  setText("#status-line", label);
  if (hotkey !== undefined) {
    setText("#status-meta", `${formatHotkey(hotkey)} · клик по иконке — меню`);
  }
  const toggle = document.querySelector<HTMLButtonElement>("#toggle");
  if (toggle) {
    toggle.dataset.state = status;
    toggle.disabled = status === "transcribing";
  }
  setText("#toggle-label", TOGGLE_LABEL[status]);
}

function applyEngine(state: Pick<UiState, "engine_ready" | "engine_error">) {
  const engine = state.engine_ready
    ? "Модель готова"
    : state.engine_error
      ? state.engine_error
      : "Модель загружается…";
  setText("#engine-line", engine);
}

function applyPermissions(state: Pick<UiState, "accessibility_trusted" | "microphone_trusted">) {
  const section = document.querySelector<HTMLElement>("#permissions");
  const micRow = document.querySelector<HTMLElement>("#perm-mic");
  const axRow = document.querySelector<HTMLElement>("#perm-ax");
  const micDot = document.querySelector<HTMLElement>("#mic-dot");
  const axDot = document.querySelector<HTMLElement>("#ax-dot");
  const micOk = state.microphone_trusted;
  const axOk = state.accessibility_trusted;

  if (micOk) {
    setText("#mic-status", "Выдан Dictator");
    micDot?.setAttribute("data-state", "ok");
  } else {
    setText("#mic-status", "Нужен, чтобы писать голос");
    micDot?.setAttribute("data-state", "info");
  }
  if (axOk) {
    setText("#ax-status", "Выдан Dictator");
    axDot?.setAttribute("data-state", "ok");
  } else {
    setText("#ax-status", "Добавьте Dictator в системных настройках");
    axDot?.setAttribute("data-state", "warn");
  }

  if (section) section.hidden = micOk && axOk;
  if (micRow) {
    micRow.hidden = micOk;
    micRow.classList.toggle("solo", !micOk && axOk);
  }
  if (axRow) {
    axRow.hidden = axOk;
    axRow.classList.toggle("solo", !axOk && micOk);
  }
}

function fillForm(state: UiState) {
  const hotkey = document.querySelector<HTMLInputElement>("#hotkey");
  const paste = document.querySelector<HTMLInputElement>("#paste_enabled");
  const originalField = document.querySelector<HTMLInputElement>("#paste_only_original_field");
  const fillers = document.querySelector<HTMLInputElement>("#strip_fillers");
  const ptt = document.querySelector<HTMLInputElement>("#ptt_enabled");
  const pttKey = document.querySelector<HTMLSelectElement>("#ptt_key");
  const pttLock = document.querySelector<HTMLInputElement>("#ptt_double_tap_lock");
  const preload = document.querySelector<HTMLInputElement>("#preload_model");
  const diarization = document.querySelector<HTMLInputElement>("#diarization_enabled");
  const speakers = document.querySelector<HTMLSelectElement>("#diarization_speakers");
  const chunked = document.querySelector<HTMLInputElement>("#diarization_chunked");
  const historyEnabled = document.querySelector<HTMLInputElement>("#history_enabled");
  const historyAudio = document.querySelector<HTMLInputElement>("#history_audio");
  if (hotkey) hotkey.value = state.settings.hotkey;
  setText("#hotkey-display", formatHotkey(state.settings.hotkey));
  if (paste) paste.checked = state.settings.paste_enabled;
  if (originalField) originalField.checked = state.settings.paste_only_original_field;
  syncPasteOptions();
  if (fillers) fillers.checked = state.settings.strip_fillers;
  if (ptt) ptt.checked = state.settings.ptt_enabled;
  if (pttKey) pttKey.value = PTT_HINT[state.settings.ptt_key] ? state.settings.ptt_key : "right_command";
  if (pttLock) pttLock.checked = state.settings.ptt_double_tap_lock;
  syncPttOptions();
  if (preload) preload.checked = state.settings.preload_model;
  if (diarization) diarization.checked = state.settings.diarization_enabled;
  if (speakers) {
    const count = state.settings.diarization_speakers;
    speakers.value = count === 2 || count === 3 ? String(count) : "-1";
  }
  if (chunked) chunked.checked = state.settings.diarization_chunked;
  syncDiarizationOptions();
  if (historyEnabled) historyEnabled.checked = state.settings.history_enabled;
  if (historyAudio) historyAudio.checked = state.settings.history_audio;
  syncHistoryOptions();
  keptRecordingLimit = state.settings.max_recording_seconds;
  fillMicrophones(state);
  setText("#app-version", state.app_version);
  applyPermissions(state);
  applyEngine(state);
  applyStatus(state.status, state.status_label, state.settings.hotkey);
}

function readForm(): Settings {
  const hotkey = document.querySelector<HTMLInputElement>("#hotkey")?.value.trim() ?? "";
  const paste = document.querySelector<HTMLInputElement>("#paste_enabled")?.checked ?? true;
  const originalField =
    document.querySelector<HTMLInputElement>("#paste_only_original_field")?.checked ?? false;
  const fillers = document.querySelector<HTMLInputElement>("#strip_fillers")?.checked ?? true;
  const ptt = document.querySelector<HTMLInputElement>("#ptt_enabled")?.checked ?? true;
  const pttKey = document.querySelector<HTMLSelectElement>("#ptt_key")?.value ?? "right_command";
  const pttLock = document.querySelector<HTMLInputElement>("#ptt_double_tap_lock")?.checked ?? true;
  const preload = document.querySelector<HTMLInputElement>("#preload_model")?.checked ?? true;
  const diarization =
    document.querySelector<HTMLInputElement>("#diarization_enabled")?.checked ?? false;
  const speakersRaw = Number(
    document.querySelector<HTMLSelectElement>("#diarization_speakers")?.value,
  );
  const speakers = speakersRaw === 2 || speakersRaw === 3 ? speakersRaw : -1;
  const chunked =
    document.querySelector<HTMLInputElement>("#diarization_chunked")?.checked ?? false;
  const historyEnabled =
    document.querySelector<HTMLInputElement>("#history_enabled")?.checked ?? false;
  const historyAudio =
    document.querySelector<HTMLInputElement>("#history_audio")?.checked ?? false;
  const mic = document.querySelector<HTMLSelectElement>("#microphone_name")?.value.trim() ?? "";
  return {
    hotkey,
    paste_enabled: paste,
    paste_only_original_field: originalField,
    strip_fillers: fillers,
    ptt_enabled: ptt,
    ptt_key: pttKey,
    ptt_double_tap_lock: pttLock,
    microphone_name: mic === "" ? null : mic,
    model_name: "v3_e2e_rnnt",
    preload_model: preload,
    diarization_enabled: diarization,
    diarization_speakers: speakers,
    diarization_chunked: chunked,
    history_enabled: historyEnabled,
    history_audio: historyAudio,
    max_recording_seconds: keptRecordingLimit,
  };
}

function showFormStatus(message: string, error = false) {
  const el = document.querySelector<HTMLElement>("#form-status");
  if (!el) return;
  window.clearTimeout(toastTimer);
  el.hidden = !message;
  el.classList.toggle("error", error);
  el.textContent = message;
  if (message && !error) {
    toastTimer = window.setTimeout(() => {
      el.hidden = true;
    }, 1600);
  }
}

const PTT_HINT: Record<string, string> = {
  right_command: "Правый ⌘",
  left_command: "Левый ⌘",
  right_control: "Правый Ctrl",
  left_control: "Левый Ctrl",
  right_option: "Правый Option / Alt",
};

function syncPasteOptions() {
  const enabled = document.querySelector<HTMLInputElement>("#paste_enabled")?.checked ?? true;
  const guard = document.querySelector<HTMLInputElement>("#paste_only_original_field");
  if (!guard) return;
  guard.disabled = !enabled;
  guard.closest(".row")?.classList.toggle("muted", !enabled);
}

function syncPttOptions() {
  const enabled = document.querySelector<HTMLInputElement>("#ptt_enabled")?.checked ?? true;
  const key = document.querySelector<HTMLSelectElement>("#ptt_key")?.value ?? "right_command";
  const hint = document.querySelector<HTMLElement>("#ptt-hint");
  if (hint) hint.textContent = PTT_HINT[key] ?? PTT_HINT.right_command;
  for (const id of ["#ptt_key", "#ptt_double_tap_lock"]) {
    const control = document.querySelector<HTMLInputElement | HTMLSelectElement>(id);
    if (!control) continue;
    control.disabled = !enabled;
    control.closest(".row")?.classList.toggle("muted", !enabled);
  }
}

function syncDiarizationOptions() {
  const enabled =
    document.querySelector<HTMLInputElement>("#diarization_enabled")?.checked ?? false;
  for (const id of ["#diarization_speakers", "#diarization_chunked"]) {
    const control = document.querySelector<HTMLInputElement | HTMLSelectElement>(id);
    if (!control) continue;
    control.disabled = !enabled;
    control.closest(".row")?.classList.toggle("muted", !enabled);
  }
}

function syncHistoryOptions() {
  const enabled =
    document.querySelector<HTMLInputElement>("#history_enabled")?.checked ?? false;
  const audio = document.querySelector<HTMLInputElement>("#history_audio");
  if (!audio) return;
  audio.disabled = !enabled;
  audio.closest(".row")?.classList.toggle("muted", !enabled);
}

type TabId = "settings" | "dictionary";

const TAB_STORAGE_KEY = "dictator.active-tab";

function applyTab(tab: TabId) {
  const panels: Record<TabId, HTMLElement | null> = {
    settings: document.querySelector("#panel-settings"),
    dictionary: document.querySelector("#panel-dictionary"),
  };
  for (const id of ["settings", "dictionary"] as const) {
    const active = id === tab;
    const button = document.querySelector<HTMLButtonElement>(`#tab-${id}`);
    if (button) {
      button.setAttribute("aria-selected", String(active));
      button.tabIndex = active ? 0 : -1;
    }
    const panel = panels[id];
    if (panel) panel.hidden = !active;
  }
  try {
    localStorage.setItem(TAB_STORAGE_KEY, tab);
  } catch {
    /* browser preview */
  }
}

function queueSave() {
  if (capturingHotkey) return;
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => {
    void persist();
  }, 280);
}

async function persist() {
  if (capturingHotkey) return;
  if (persistInFlight) {
    persistQueued = true;
    return;
  }
  persistInFlight = true;
  try {
    const saved = await invoke<Settings>("save_settings", { settings: readForm() });
    const hotkey = document.querySelector<HTMLInputElement>("#hotkey");
    if (hotkey) hotkey.value = saved.hotkey;
    if (!capturingHotkey) {
      setText("#hotkey-display", formatHotkey(saved.hotkey));
    }
    applyStatus(
      (document.body.dataset.status as AppStatus) ?? "idle",
      document.querySelector("#status-line")?.textContent || STATUS_LABEL.idle,
      saved.hotkey,
    );
    showFormStatus("Сохранено");
    void refreshHistory();
  } catch (error) {
    showFormStatus(String(error), true);
    try {
      await invoke("resume_hotkey");
      await reload();
    } catch {
      /* preview */
    }
  } finally {
    persistInFlight = false;
    if (persistQueued) {
      persistQueued = false;
      void persist();
    }
  }
}

async function reload() {
  const state = await invoke<UiState>("get_state");
  fillForm(state);
}

async function refreshPermissions() {
  try {
    const state = await invoke<UiState>("get_state");
    applyPermissions(state);
    applyEngine(state);
  } catch {
    /* preview */
  }
}

function setUpdateStatus(text: string, state: "" | "ok" | "error") {
  const el = $("#update-status");
  if (!(el instanceof HTMLElement)) return;
  el.textContent = text;
  el.hidden = text === "";
  if (state) el.dataset.state = state;
  else delete el.dataset.state;
}

async function checkForUpdates() {
  const button = document.querySelector<HTMLButtonElement>("#check-update");
  const download = document.querySelector<HTMLButtonElement>("#download-update");
  if (!button || button.disabled) return;
  button.disabled = true;
  button.textContent = "Проверяем…";
  if (download) download.hidden = true;
  setUpdateStatus("Сравниваем с GitHub…", "");
  try {
    const info = await invoke<UpdateInfo>("check_update");
    if (info.available) {
      releaseUrl = info.url;
      setUpdateStatus(`Доступна версия ${info.latest} — у вас ${info.current}`, "ok");
      if (download) {
        download.textContent = `Скачать ${info.latest}`;
        download.hidden = false;
      }
    } else {
      releaseUrl = "";
      setUpdateStatus(`У вас последняя версия ${info.current}`, "ok");
    }
  } catch (error) {
    setUpdateStatus(String(error), "error");
  } finally {
    button.disabled = false;
    button.textContent = "Проверить";
  }
}

async function openReleasePage() {
  if (!releaseUrl) return;
  try {
    await invoke("open_release", { url: releaseUrl });
  } catch (error) {
    setUpdateStatus(String(error), "error");
  }
}

function previewState(): UiState {
  return {
    status: "idle",
    status_label: "Ожидание",
    settings: {
      hotkey: "ctrl+shift+d",
      paste_enabled: true,
      paste_only_original_field: false,
      strip_fillers: true,
      ptt_enabled: true,
      ptt_key: "right_command",
      ptt_double_tap_lock: true,
      microphone_name: "MacBook Pro Microphone",
      model_name: "v3_e2e_rnnt",
      preload_model: true,
      diarization_enabled: false,
      diarization_speakers: -1,
      diarization_chunked: false,
      history_enabled: false,
      history_audio: false,
      max_recording_seconds: 180,
    },
    recording_wired: true,
    engine_ready: true,
    engine_error: null,
    microphones: [
      { name: "MacBook Pro Microphone", kind: "builtin" },
      { name: "AirPods Pro", kind: "bluetooth" },
    ],
    accessibility_trusted: false,
    microphone_trusted: false,
    app_version: "0.3.0",
  };
}

window.addEventListener("DOMContentLoaded", async () => {
  try {
    await reload();
  } catch {
    fillForm(previewState());
    showFormStatus("Превью без приложения — запись и сохранение здесь не работают.", true);
  }
  void mountDictionary();
  void mountHistory();

  document.querySelector("#settings-form")?.addEventListener("submit", (event) => {
    event.preventDefault();
    void persist();
  });
  document.querySelector("#settings-form")?.addEventListener("change", () => {
    syncDiarizationOptions();
    syncPttOptions();
    syncPasteOptions();
    syncHistoryOptions();
    queueSave();
  });
  document.querySelector("#toggle")?.addEventListener("click", async () => {
    const status = await invoke<AppStatus>("toggle_recording");
    applyStatus(status, STATUS_LABEL[status]);
  });

  for (const id of ["settings", "dictionary"] as const) {
    document.querySelector(`#tab-${id}`)?.addEventListener("click", () => applyTab(id));
  }
  document.querySelector(".tabs")?.addEventListener("keydown", (event: Event) => {
    if (!(event instanceof KeyboardEvent)) return;
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    const next: TabId =
      document.querySelector("#tab-settings")?.getAttribute("aria-selected") === "true"
        ? "dictionary"
        : "settings";
    applyTab(next);
    document.querySelector<HTMLElement>(`#tab-${next}`)?.focus();
  });
  try {
    applyTab(localStorage.getItem(TAB_STORAGE_KEY) === "dictionary" ? "dictionary" : "settings");
  } catch {
    applyTab("settings");
  }

  document.querySelector("#open-mic")?.addEventListener("click", () => {
    void invoke("open_permission", { kind: "microphone" });
  });
  document.querySelector("#open-ax")?.addEventListener("click", () => {
    void invoke("open_permission", { kind: "accessibility" });
  });

  document.querySelector("#check-update")?.addEventListener("click", () => {
    void checkForUpdates();
  });
  document.querySelector("#download-update")?.addEventListener("click", () => {
    void openReleasePage();
  });

  document.querySelector("#microphone_name")?.addEventListener("change", updateMicHint);

  document.querySelector("#hotkey-display")?.addEventListener("click", (event) => {
    event.preventDefault();
    void startHotkeyCapture();
  });

  window.addEventListener(
    "keydown",
    (event) => {
      if (!capturingHotkey) return;
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") {
        void cancelHotkeyCapture();
        return;
      }
      const combo = comboFromKeyboardEvent(event);
      if (!combo) {
        paintCapturePreview(event);
        return;
      }
      const hidden = document.querySelector<HTMLInputElement>("#hotkey");
      if (hidden) hidden.value = combo;
      setCapturing(false);
      void persist();
    },
    true,
  );

  window.addEventListener(
    "keyup",
    (event) => {
      if (!capturingHotkey) return;
      paintCapturePreview(event);
    },
    true,
  );

  window.addEventListener("mousedown", (event) => {
    if (!capturingHotkey) return;
    const button = document.querySelector("#hotkey-display");
    if (button && !button.contains(event.target as Node)) {
      void cancelHotkeyCapture();
    }
  });

  await listen<AppStatus>("status-changed", async (event) => {
    const status = event.payload;
    applyStatus(status, STATUS_LABEL[status]);
    try {
      const state = await invoke<UiState>("get_state");
      applyEngine(state);
      applyPermissions(state);
      applyStatus(state.status, state.status_label, state.settings.hotkey);
    } catch {
      /* settings window may be hidden */
    }
    void refreshHistory();
    void refreshDictFromLast();
  });

  try {
    await getCurrentWindow().onFocusChanged(({ payload: focused }) => {
      if (focused) void refreshPermissions();
      else void cancelHotkeyCapture();
    });
  } catch {
    /* browser preview */
  }
});
