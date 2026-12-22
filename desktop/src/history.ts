import { invoke } from "@tauri-apps/api/core";

type HistoryItem = {
  text: string;
  at_ms: number;
  has_audio: boolean;
};

function canInvoke(): boolean {
  return "__TAURI_INTERNALS__" in window;
}

function timeLabel(atMs: number): string {
  try {
    return new Date(atMs).toLocaleTimeString("ru-RU", {
      hour: "2-digit",
      minute: "2-digit",
    });
  } catch {
    return "";
  }
}

function appendItem(item: HistoryItem, index: number) {
  const template = document.querySelector<HTMLTemplateElement>("#history-item");
  const list = document.querySelector("#history-list");
  const row = template?.content.firstElementChild?.cloneNode(true);
  if (!(row instanceof HTMLElement) || !list) return;
  const time = row.querySelector<HTMLElement>(".history-time");
  const text = row.querySelector<HTMLElement>(".history-text");
  if (time) time.textContent = timeLabel(item.at_ms);
  if (text) {
    text.textContent = item.text;
    text.title = item.text;
  }
  const copy = row.querySelector<HTMLButtonElement>(".copy");
  if (copy) copy.dataset.index = String(index);
  const listen = row.querySelector<HTMLButtonElement>(".listen");
  if (listen) {
    listen.hidden = !item.has_audio;
    listen.dataset.index = String(index);
  }
  list.append(row);
}

export async function refreshHistory() {
  const list = document.querySelector<HTMLElement>("#history-list");
  const empty = document.querySelector<HTMLElement>("#history-empty");
  if (!list) return;
  let items: HistoryItem[] = [];
  if (canInvoke()) {
    try {
      items = await invoke<HistoryItem[]>("get_history");
    } catch {
      items = [];
    }
  }
  list.replaceChildren();
  for (const [index, item] of items.entries()) appendItem(item, index);
  list.hidden = items.length === 0;
  if (empty) {
    const enabled =
      document.querySelector<HTMLInputElement>("#history_enabled")?.checked ?? false;
    empty.textContent = enabled
      ? "Здесь появятся последние фразы."
      : "История выключена. Новые фразы не запоминаются.";
    empty.hidden = items.length > 0;
  }
}

export async function mountHistory() {
  await refreshHistory();

  document.querySelector("#history-list")?.addEventListener("click", (event) => {
    const target = event.target;
    if (!(target instanceof HTMLElement) || !canInvoke()) return;
    const copy = target.closest<HTMLButtonElement>(".copy");
    if (copy) {
      const index = Number(copy.dataset.index);
      if (Number.isInteger(index)) void invoke("copy_history_item", { index });
      return;
    }
    const listen = target.closest<HTMLButtonElement>(".listen");
    if (listen) {
      const index = Number(listen.dataset.index);
      if (Number.isInteger(index)) void invoke("play_history_item", { index });
    }
  });

  document.querySelector("#history-clear")?.addEventListener("click", () => {
    if (!canInvoke()) return;
    void invoke("clear_history").then(() => refreshHistory());
  });
}