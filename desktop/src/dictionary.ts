import { invoke } from "@tauri-apps/api/core";

type DictRule = {
  heard: string;
  write: string;
  cases: boolean;
};

const MAX_RULES = 200;
const MAX_CHARS = 80;

function canInvoke(): boolean {
  return "__TAURI_INTERNALS__" in window;
}

let saveTimer: number | undefined;
let saveInFlight = false;
let saveQueued = false;
let addError = "";
let saveError = "";
let previewGen = 0;

function chars(value: string): number {
  return Array.from(value).length;
}

function showDictError(message: string) {
  const el = document.querySelector<HTMLElement>("#dict-error");
  if (!el) return;
  el.hidden = message.length === 0;
  el.textContent = message;
}

function overlong(): boolean {
  const rows = Array.from(document.querySelectorAll<HTMLElement>("#dict-rules .rule"));
  for (const row of rows) {
    const heard = row.querySelector<HTMLInputElement>(".heard")?.value.trim() ?? "";
    const write = row.querySelector<HTMLInputElement>(".write")?.value.trim() ?? "";
    if (chars(heard) > MAX_CHARS || chars(write) > MAX_CHARS) return true;
  }
  return false;
}

function refreshDictError() {
  if (overlong()) {
    showDictError("Сократите поле до 80 символов. Такое правило не сохранится.");
    return;
  }
  showDictError(addError || saveError);
}

function readRules(): DictRule[] {
  return Array.from(document.querySelectorAll<HTMLElement>("#dict-rules .rule")).map((row) => ({
    heard: row.querySelector<HTMLInputElement>(".heard")?.value ?? "",
    write: row.querySelector<HTMLInputElement>(".write")?.value ?? "",
    cases: row.querySelector<HTMLInputElement>(".cases")?.checked ?? false,
  }));
}

function syncEmpty() {
  const empty = document.querySelector<HTMLElement>("#dict-empty");
  const hasRule = document.querySelector("#dict-rules .rule");
  if (empty) empty.hidden = hasRule !== null;
}

function appendRow(rule: DictRule) {
  const template = document.querySelector<HTMLTemplateElement>("#dict-rule");
  const tbody = document.querySelector("#dict-rules");
  const row = template?.content.firstElementChild?.cloneNode(true);
  if (!(row instanceof HTMLElement) || !tbody) return;
  const heard = row.querySelector<HTMLInputElement>(".heard");
  const write = row.querySelector<HTMLInputElement>(".write");
  const cases = row.querySelector<HTMLInputElement>(".cases");
  if (heard) heard.value = rule.heard;
  if (write) write.value = rule.write;
  if (cases) cases.checked = rule.cases;
  tbody.append(row);
}

function render(rules: DictRule[]) {
  document.querySelectorAll("#dict-rules .rule").forEach((row) => row.remove());
  for (const rule of rules) appendRow(rule);
  syncEmpty();
}

async function refreshPreview() {
  const gen = ++previewGen;
  if (!canInvoke()) return;
  const text = document.querySelector<HTMLInputElement>("#dict-check")?.value ?? "";
  try {
    const result = await invoke<string>("preview_dictionary", { text, rules: readRules() });
    if (gen !== previewGen) return;
    const out = document.querySelector("#dict-check-out");
    if (out) out.textContent = result;
  } catch {
    if (gen !== previewGen) return;
    const out = document.querySelector("#dict-check-out");
    if (out) out.textContent = "";
  }
}

function queueSave() {
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => {
    void persistDictionary();
  }, 280);
}

async function persistDictionary() {
  if (!canInvoke()) return;
  if (saveInFlight) {
    saveQueued = true;
    return;
  }
  saveInFlight = true;
  const rules = readRules();
  try {
    await invoke("save_dictionary", { rules });
    saveError = "";
  } catch (error) {
    saveError = String(error);
  } finally {
    saveInFlight = false;
    refreshDictError();
    if (saveQueued) {
      saveQueued = false;
      void persistDictionary();
    }
  }
}

function addRule() {
  const heard = document.querySelector<HTMLInputElement>("#dict-add-heard")?.value.trim() ?? "";
  const write = document.querySelector<HTMLInputElement>("#dict-add-write")?.value.trim() ?? "";
  const cases = document.querySelector<HTMLInputElement>("#dict-add-cases")?.checked ?? false;
  if (!heard || !write) {
    addError = "Заполните «Слышит» и «Писать так».";
    refreshDictError();
    return;
  }
  if (chars(heard) > MAX_CHARS || chars(write) > MAX_CHARS) {
    addError = "Сократите поле до 80 символов. Такое правило не сохранится.";
    refreshDictError();
    return;
  }
  if (document.querySelectorAll("#dict-rules .rule").length >= MAX_RULES) {
    addError = "Удалите правило: в словаре уже 200.";
    refreshDictError();
    return;
  }
  addError = "";
  appendRow({ heard, write, cases });
  const heardInput = document.querySelector<HTMLInputElement>("#dict-add-heard");
  const writeInput = document.querySelector<HTMLInputElement>("#dict-add-write");
  const casesInput = document.querySelector<HTMLInputElement>("#dict-add-cases");
  if (heardInput) heardInput.value = "";
  if (writeInput) writeInput.value = "";
  if (casesInput) casesInput.checked = false;
  syncEmpty();
  refreshDictError();
  queueSave();
  void refreshPreview();
}

export async function refreshDictFromLast() {
  const button = document.querySelector<HTMLButtonElement>("#dict-from-last");
  if (!button) return;
  if (!canInvoke()) {
    button.hidden = true;
    return;
  }
  try {
    const phrase = await invoke<string | null>("get_last_phrase");
    button.hidden = phrase === null || phrase.trim() === "";
  } catch {
    button.hidden = true;
  }
}

async function fillFromLastPhrase() {
  if (!canInvoke()) return;
  try {
    const phrase = await invoke<string | null>("get_last_phrase");
    if (!phrase) return;
    const heard = document.querySelector<HTMLInputElement>("#dict-add-heard");
    if (heard) heard.value = phrase;
    addError = "";
    refreshDictError();
    document.querySelector<HTMLInputElement>("#dict-add-write")?.focus();
  } catch {
    /* preview */
  }
}

export async function mountDictionary() {
  const root = document.querySelector("#dictionary");
  if (!root) return;

  try {
    const rules = await invoke<DictRule[]>("get_dictionary");
    render(rules);
  } catch {
    render([]);
  }

  root.addEventListener("input", (event) => {
    const target = event.target;
    if (!(target instanceof HTMLElement) || !target.closest(".rule")) return;
    addError = "";
    refreshDictError();
    queueSave();
    void refreshPreview();
  });
  root.addEventListener("change", (event) => {
    const target = event.target;
    if (!(target instanceof HTMLElement) || !target.closest(".rule")) return;
    addError = "";
    refreshDictError();
    queueSave();
    void refreshPreview();
  });
  root.addEventListener("click", (event) => {
    const target = event.target;
    if (!(target instanceof HTMLElement)) return;
    const button = target.closest(".delete");
    if (!button) return;
    button.closest(".rule")?.remove();
    addError = "";
    syncEmpty();
    refreshDictError();
    queueSave();
    void refreshPreview();
  });

  document.querySelector("#dict-add")?.addEventListener("click", addRule);
  for (const id of ["#dict-add-heard", "#dict-add-write"]) {
    document.querySelector(id)?.addEventListener("keydown", (event) => {
      if (!(event instanceof KeyboardEvent) || event.key !== "Enter") return;
      event.preventDefault();
      addRule();
    });
    document.querySelector(id)?.addEventListener("input", () => {
      addError = "";
      refreshDictError();
    });
  }
  document.querySelector("#dict-check")?.addEventListener("input", () => {
    void refreshPreview();
  });
  document.querySelector("#dict-from-last")?.addEventListener("click", () => {
    void fillFromLastPhrase();
  });

  syncEmpty();
  void refreshPreview();
  void refreshDictFromLast();
}
