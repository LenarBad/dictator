# Диаризация (разделение говорящих)

Установка и использование: [INSTALL.md](INSTALL.md). Ниже — как фича устроена, не план.

Диаризация вошла в релиз **0.6.0** и работает на desktop (macOS и Windows — один бинарь). На Android её нет ([ANDROID.md](ANDROID.md)). По умолчанию **выключена**: в настройках «Диаризация» тумблер «Разделять говорящих», выбор «Спикеров» (Авто / 2 / 3) и экспериментальный режим «По ходу записи».

Что это делает: в диалоге раскладывает реплики по **анонимным** меткам «Спикер 1 / Спикер 2 / …». Имена не узнаёт; перебивки (два голоса одновременно) остаются одной кашей.

## Две модели, не три стека

Диаризация в sherpa — два ONNX на CPU (`provider = cpu`), плюс уже лежащий GigaAM для текста. GigaAM голоса не различает — рядом ставится второй движок, Python и PyTorch не нужны.

| Файл | Роль | Откуда |
|---|---|---|
| pyannote `model.int8.onnx` (~1.5 МБ) | Где речь, границы реплик | [speaker-segmentation-models](https://github.com/k2-fsa/sherpa-onnx/releases/tag/speaker-segmentation-models) |
| NeMo TitaNet Small (~19 МБ) | Вектор голоса на кусок | [speaker-recongition-models](https://github.com/k2-fsa/sherpa-onnx/releases/tag/speaker-recongition-models) |
| GigaAM e2e RNNT | Текст | как обычно, [fetch-stt-model.sh](../scripts/fetch-stt-model.sh) |

Лицензии Apache 2.0 / MIT, в продукт годятся; записи в THIRD_PARTY_NOTICES.md нет. Веса качает `scripts/fetch-diarize-model.sh` (SHA-256 закреплён) в `desktop/src-tauri/resources/diarize/` — в бандле это ~12 МБ, а не второй GigaAM. Крейт `sherpa_onnx::OfflineSpeakerDiarization` уже умеет всё это, отдельный crate не нужен.

TitaNet и 3D-Speaker взаимозаменяемы; зафиксирован TitaNet Small. Если на русских диалогах путает спикеров — свап на `3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx` без смены API. RevAI Reverb не брать: лицензия Rev Non-Production.

## Пайплайн

С тумблером вкл. порядок другой: **сначала вся запись, потом GigaAM по кускам**. Лимит ~25 с у RNNT остаётся только на сегмент.

```
WAV 16 kHz mono (сессия до часа, с диаризацией целиком)
        │
        └─ diarization_enabled = true
              │
              ▼
     OfflineSpeakerDiarization::process(samples)
              │  [start, end, speaker_id]…
              ▼
     склеить соседние куски одного спикера
              │
              ▼
     каждый кусок → GigaAM (если >24 с — slice_wav_for_asr)
              │
              ▼
     1 спикер  → обычная строка (без префиксов)
     2+        → «Спикер 1: …» / «Спикер 2: …»
              │
              ▼
     paste — Mac/Windows как обычно (Cmd+V / Ctrl+V)
```

Резать WAV на 20 с **до** диаризации нельзя: кластеризация не увидит, что это те же люди. Кластеризация: `threshold = 0.5` (sherpa default); «Спикеров: 2/3» передаёт `num_clusters = 2|3`, «Авто» — `-1` (порог решает сам).

## Где код

```
desktop/src-tauri/src/
  diarize.rs          # Diarizer: ленивая загрузка моделей, process(), num_clusters/threshold
  speakers.rs         # склейка сегментов, формат «Спикер N: …»
  chunk_diarize.rs    # экспериментальный режим «По ходу записи»: куски помечаются во время записи
  wav.rs              # slice_wav_for_asr (20 с, перекрытие 0.25 с)
  settings.rs         # diarization_enabled / diarization_speakers / diarization_chunked
  pipeline.rs         # ветка «с диаризацией» после стопа
```

`Diarizer` грузится **лениво**: если тумблер выключен — ни одной лишней сессии; включили после первого запуска — diarizer создаётся при первой такой записи. При выключенном тумблере путь распознавания не меняется.

## Что не делает

- Не узнаёт имена («Маша»). Только анонимные `Спикер N`; identification (запись образцов) — отдельный follow-up.
- Не чинит перебивки.
- Не заменяет GigaAM: текст по-прежнему пишет она.

## Риски

- **Порог кластеризации.** На двух похожих голосах будет один спикер; на одном с паузами — ложный второй. v1 живёт с default + выбор 2/3, без свободной крутилки.
- **RAM.** Две ONNX-сессии в процессе; на 8 ГБ Mac обычно ок. Не грузить diarizer, если тумблер выкл.
- **RTF.** Диаризация + N вызовов GigaAM длиннее одной транскрипции: с диаризацией один проход в конце. Режим «По ходу записи» (chunk_diarize.rs) — эксперимент против этого: разбирает и помечает диалог кусками, пока идёт запись.