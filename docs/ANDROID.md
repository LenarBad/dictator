# Dictator на Android

Установка для пользователя: [INSTALL.md](INSTALL.md). Ниже — как устроен Android-адаптер, не план.

Android — тот же продукт, что desktop: офлайн, русский, GigaAM через sherpa-onnx, без аккаунта и сети после установки. Но не Tauri-порт, а отдельное native-приложение на Kotlin: на телефоне нет глобального хоткея, а текст в чужое поле вставляется только из IME (`InputConnection.commitText()`).

**Android 10+ (API 29), только `arm64-v8a`.** APK с GitHub Releases (тег `android-v*`), не Play Store. Версия — своя линия (`android/app/build.gradle.kts` `versionName`), отдельно от desktop.

## Три входа

| Откуда старт | Куда текст |
|---|---|
| Микрофон на панели IME (Dictator как клавиатура) | `commitText` в поле + копия в буфер; опциональный возврат к прежней клавиатуре |
| Плитка Quick Settings | Буфер + уведомление «Скопирова­но, вставьте»; в окне сессии текст можно исправить и додиктовать (ниже); `InputConnection` живёт только в IME |
| `ACTION_RECOGNIZE_SPEECH` (FlorisBoard, HeliBoard, AOSP, SwiftKey) | Bundle распознавания в вызывающее приложение |

**Gboard и Samsung Keyboard свой микрофон третьим не отдают** — ограничение рынка, не баг. Dictator — голосовая клавиатура рядом с Gboard, не замена: нажатия не читаются.

## Архитектура

```
IME / плитка / Recognition UI     ← процесс приложения, без ONNX
SttService (process :stt)         ← микрофон, GigaAM (sherpa-onnx JNI), AIDL
SetupActivity                     ← мастер первого запуска
```

- Bound service в `:stt` с AIDL (`ISttService` / `ISttCallback`), статусы Idle / Recording / Transcribing, повторный `start` во время записи = `stop`.
- Веса GigaAM лежат в `assets/gigaam/` (mmap, `noCompress`, без extract в `filesDir`); CI копирует их из `desktop/src-tauri/resources/gigaam/` через `scripts/fetch-stt-model.sh`.
- Чанки как на desktop: < 0.35 с — пусто, > ~24 с — куски по 20 с с перекрытием. Потолок сеанса 180 с.
- Foreground service с типом `microphone`; сессия из плитки переживает свёрнутый диалог (`TileSessionActivity`, `startActivityAndCollapse` синхронно из `onClick` — иначе на Android 14+ «Starting FGS…» и обрезанный микрофон).

## Окно сессии: правка и дозапись

Если «Закрывать окно сессии сразу после распознавания» выключено, после стопа окно переходит в просмотр: распознанный текст можно исправить прямо в окне (буфер сам синхронизируется с правкой) или очистить кнопкой «Очистить». «Записать заново» спрашивает, что делать с текущим текстом:

- «Продолжить — вставить в место курсора» — новая запись встраивается в позицию курсора в предпросмотре;
- «Продолжить — добавить в конец» — новая запись добавляется в конец;
- «Начать заново» — старый текст стирается, результат его заменяет.

Слияние — чистая функция `TranscriptMerge` (юнит-тесты). Состояние дозаписи живёт в `TileRerunState` на уровне процесса: если свернуть окно во время дозаписи, новое окно подключится к идущей сессии и слинёт результат с прежним текстом. При ошибке записи прежний текст возвращается в окно и в буфер.

## Где код

```
android/app/src/main/
  AndroidManifest.xml             # INTERNET только для ручной проверки обновлений
  aidl/io/lenar/dictator/stt/     # ISttService, ISttCallback
  java/io/lenar/dictator/
    ime/DictatorImeService.kt     # голосовая клавиатура (ViewBinding + XML, без Compose)
    stt/SttService.kt             # android:process=":stt"
    stt/Engine.kt                 # sherpa-onnx OfflineRecognizer, только из :stt
    stt/AudioRecorder.kt, Chunker.kt, SegmentGate.kt, SttContract.kt
    tile/DictatorTileService.kt, TileSessionActivity.kt, TileSessionLaunch.kt,
    tile/TranscriptMerge.kt
    recog/DictatorRecognitionService.kt
    settings/SetupActivity.kt, SetupGate.kt, DictatorPrefs.kt, UpdateChecker.kt
  res/xml/method.xml              # subtype ru-RU, imeSubtypeMode="voice"
```

Настройки (`SharedPreferences`, `DictatorPrefs`): `return_to_previous_ime`, `paste_enabled` (false = только буфер), `preload_model`, `close_session_immediately`, `show_transcript`, `live_chunks` (распознавание по частям во время записи).

## Сборка и релиз

- Workflow `.github/workflows/release-android.yml`: `ubuntu-latest`, JDK 17, fetch модели → assets → `:app:assembleRelease`. Артефакт **`Dictator-android-arm64.apk`**.
- Тег `android-v*` создаёт отдельный GitHub Release (`make_latest: false`, значок Latest остаётся у desktop); `workflow_dispatch` — только артефакты без релиза.
- Подпись sideload-ключом из репозитория (`android/sideload.jks` + `keystore.properties`): обновления APK встают поверх; кто хочет — переподписывает своим.
- На телефоне не ставить Android Studio: только установка APK из Actions или Release.

## Известные ограничения и follow-up

- RTF GigaAM RNNT на среднем Snapdragon может быть высоким. Если так — CTC-модель (`sherpa-onnx-nemo-ctc-punct-giga-am-v3-russian-…`), не смена UX.
- 16 KB страницы (Pixel 8 / Android 15): `.so` из AAR sherpa должны быть выровнены; иначе обновить sherpa.
- ABI кроме `arm64-v8a` не собирается; NNAPI/GPU выключены (`provider = cpu`).
- Диаризации на Android нет (в отличие от desktop — [DIARIZATION.md](DIARIZATION.md)).
