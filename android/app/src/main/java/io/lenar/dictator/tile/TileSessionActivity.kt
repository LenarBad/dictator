package io.lenar.dictator.tile

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.RemoteException
import android.text.Editable
import android.text.TextWatcher
import android.view.View
import android.view.WindowManager
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import com.google.android.material.button.MaterialButton
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import io.lenar.dictator.R
import io.lenar.dictator.settings.DictatorPrefs
import io.lenar.dictator.settings.SetupGate
import io.lenar.dictator.stt.ISttCallback
import io.lenar.dictator.stt.ISttService
import io.lenar.dictator.stt.SttContract
import io.lenar.dictator.stt.SttService

/**
 * Visible session UI started from the QS tile.
 *
 * Android 14+ blocks microphone foreground services from a pure [TileService]
 * click (while-in-use permission). A real activity puts the app in foreground
 * so [:stt] can record.
 *
 * Rotation is declared in the manifest so this window is not recreated.
 * A new instance would call start(), and [SttService] treats a second start
 * as stop. If the system still recreates the window, [syncWithService] attaches
 * to the session already running in [:stt] instead of starting another one.
 */
class TileSessionActivity : AppCompatActivity() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var stt: ISttService? = null
    private var bound = false
    private var started = false
    private var finishing = false
    private var foreground = false

    private lateinit var txtStatus: TextView
    private lateinit var txtHint: TextView
    private lateinit var transcriptScroll: ScrollView
    private lateinit var txtTranscript: EditText
    private lateinit var levelBar: ProgressBar
    private lateinit var btnStop: MaterialButton
    private lateinit var btnCollapse: MaterialButton
    private lateinit var reviewActions: LinearLayout
    private lateinit var btnRecordAgain: MaterialButton
    private lateinit var btnClear: MaterialButton
    private var detachable = false
    private var review = false
    private var showTranscript = false
    private var suppressWatcher = false

    /** Last text we believe is on the clipboard; keeps redundant writes out. */
    private var lastClipboard: String? = null

    private val syncClipboardRunnable =
        Runnable { syncClipboard(txtTranscript.text?.toString().orEmpty()) }

    private val sttCallback =
        object : ISttCallback.Stub() {
            override fun onStatus(status: Int) {
                mainHandler.post { applyStatus(status) }
            }

            override fun onLevel(level: Float) {
                mainHandler.post {
                    levelBar.progress = (level * 100f).toInt().coerceIn(0, 100)
                }
            }

            override fun onPartial(source: Int, text: String?) {
                if (source != SttContract.SOURCE_TILE) return
                mainHandler.post {
                    if (finishing || review) return@post
                    revealTranscript(previewText(text.orEmpty()))
                }
            }

            override fun onResult(source: Int, text: String?) {
                if (source != SttContract.SOURCE_TILE) return
                mainHandler.post {
                    // [:stt] already copied the raw session text; on a re-record the
                    // screen ends up with the merged text, so re-sync the clipboard.
                    val body = previewText(text.orEmpty())
                    TileRerunState.clear()
                    syncClipboard(body)
                    if (body.isNotEmpty()) {
                        Toast.makeText(
                            applicationContext,
                            R.string.tile_copied_toast,
                            Toast.LENGTH_SHORT,
                        ).show()
                    } else {
                        Toast.makeText(
                            applicationContext,
                            R.string.notif_empty_body,
                            Toast.LENGTH_SHORT,
                        ).show()
                    }
                    if (showTranscript || transcriptScroll.visibility == View.VISIBLE) {
                        revealTranscript(body)
                    }
                    if (DictatorPrefs.closeSessionImmediately(this@TileSessionActivity)) {
                        finishSession()
                    } else {
                        enterReview()
                    }
                }
            }

            override fun onError(message: String?) {
                mainHandler.post {
                    Toast.makeText(
                        applicationContext,
                        message ?: getString(R.string.ime_stt_unavailable),
                        Toast.LENGTH_LONG,
                    ).show()
                    if (TileRerunState.active && !finishing) {
                        // Bring the pre-re-record text back instead of losing it.
                        val base = TileRerunState.base
                        TileRerunState.clear()
                        if (base.isNotEmpty()) {
                            revealTranscript(base)
                            syncClipboard(base)
                            enterReview()
                            return@post
                        }
                    }
                    finishSession()
                }
            }
        }

    private val connection =
        object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
                val api = ISttService.Stub.asInterface(service)
                stt = api
                bound = true
                try {
                    api.register(sttCallback)
                    if (foreground) {
                        syncWithService()
                    }
                } catch (_: RemoteException) {
                    Toast.makeText(
                        this@TileSessionActivity,
                        R.string.ime_stt_unavailable,
                        Toast.LENGTH_SHORT,
                    ).show()
                    finishSession()
                }
            }

            override fun onServiceDisconnected(name: ComponentName?) {
                stt = null
                bound = false
            }
        }

    override fun onStart() {
        super.onStart()
        if (foreground || finishing || isFinishing) return
        try {
            SttService.ensureStarted(this)
            detachable = true
            foreground = true
            if (::btnCollapse.isInitialized) {
                btnCollapse.isEnabled = btnStop.isEnabled
            }
            if (bound) syncWithService()
        } catch (err: Exception) {
            Toast.makeText(
                this,
                err.message ?: getString(R.string.ime_stt_unavailable),
                Toast.LENGTH_LONG,
            ).show()
            finishSession()
        }
    }

    private fun syncWithService() {
        if (started || finishing) return
        val api = stt ?: return
        try {
            when (tileSessionLaunch(api.status(), review)) {
                TileSessionLaunch.Attach -> {
                    started = true
                    applyStatus(api.status())
                }
                TileSessionLaunch.RestoreReview -> enterReview()
                TileSessionLaunch.Start -> {
                    started = true
                    // A stale re-record state (session ended while the window was
                    // collapsed) must not merge into this fresh session.
                    TileRerunState.clear()
                    api.start(SttContract.SOURCE_TILE, DictatorPrefs.liveChunks(this))
                }
            }
        } catch (_: RemoteException) {
            Toast.makeText(this, R.string.ime_stt_unavailable, Toast.LENGTH_SHORT).show()
            finishSession()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        setContentView(R.layout.activity_tile_session)

        txtStatus = findViewById(R.id.txtStatus)
        txtHint = findViewById(R.id.txtHint)
        transcriptScroll = findViewById(R.id.transcriptScroll)
        txtTranscript = findViewById(R.id.txtTranscript)
        levelBar = findViewById(R.id.levelBar)
        btnStop = findViewById(R.id.btnStop)
        btnCollapse = findViewById(R.id.btnCollapse)
        reviewActions = findViewById(R.id.reviewActions)
        btnRecordAgain = findViewById(R.id.btnRecordAgain)
        btnClear = findViewById(R.id.btnClear)
        showTranscript = DictatorPrefs.showTranscript(this)
        if (DictatorPrefs.liveChunks(this)) {
            transcriptScroll.visibility = View.VISIBLE
        }
        btnStop.setOnClickListener { requestStop() }
        btnCollapse.setOnClickListener { collapse() }
        btnRecordAgain.setOnClickListener { onRecordAgain() }
        btnClear.setOnClickListener { onClearText() }
        txtTranscript.addTextChangedListener(watcher)
        restoreSession(savedInstanceState)

        if (!SetupGate.isVoiceReady(this)) {
            Toast.makeText(this, R.string.tile_setup_required, Toast.LENGTH_SHORT).show()
            finish()
            return
        }

        bindService(Intent(this, SttService::class.java), connection, Context.BIND_AUTO_CREATE)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(STATE_REVIEW, review)
        if (::txtTranscript.isInitialized) {
            outState.putString(STATE_TRANSCRIPT, txtTranscript.text?.toString().orEmpty())
        }
    }

    private fun restoreSession(savedInstanceState: Bundle?) {
        val state = savedInstanceState ?: return
        val transcript = state.getString(STATE_TRANSCRIPT).orEmpty()
        if (transcript.isNotEmpty()) revealTranscript(transcript)
        if (state.getBoolean(STATE_REVIEW)) enterReview()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (review) finishSession() else requestStop()
    }

    private fun revealTranscript(text: String) {
        transcriptScroll.visibility = View.VISIBLE
        suppressWatcher = true
        txtTranscript.setText(text)
        suppressWatcher = false
    }

    /** What the screen shows while a session runs: merged with the previous text on a re-record. */
    private fun previewText(addition: String): String {
        if (!TileRerunState.active) return addition
        return TranscriptMerge.merge(
            TileRerunState.base,
            addition,
            TileRerunState.mode,
            TileRerunState.cursor,
        )
    }

    private fun enterReview() {
        review = true
        TileRerunState.clear()
        txtStatus.setText(R.string.tile_session_done)
        txtHint.setText(R.string.tile_session_review_hint)
        btnStop.isEnabled = true
        btnStop.setText(R.string.tile_session_close)
        // Collapse only meant something while recording was still running in the
        // background; in review there is no session left to detach from.
        btnCollapse.visibility = View.GONE
        txtTranscript.isEnabled = true
        val textShown = transcriptScroll.visibility == View.VISIBLE
        reviewActions.visibility = if (textShown) View.VISIBLE else View.GONE
        if (textShown) {
            txtTranscript.setSelection(txtTranscript.text?.length ?: 0)
        }
    }

    private fun onRecordAgain() {
        val current = txtTranscript.text?.toString().orEmpty()
        if (current.isBlank()) {
            startRerun(RerunMode.FRESH, "", 0)
            return
        }
        val cursor =
            if (txtTranscript.selectionStart >= 0) {
                txtTranscript.selectionStart
            } else {
                current.length
            }
        val options =
            arrayOf(
                getString(R.string.tile_rerun_cursor),
                getString(R.string.tile_rerun_end),
                getString(R.string.tile_rerun_fresh),
            )
        MaterialAlertDialogBuilder(this)
            .setTitle(R.string.tile_rerun_title)
            .setItems(options) { _, which ->
                when (which) {
                    0 -> startRerun(RerunMode.CONTINUE_CURSOR, current, cursor)
                    1 -> startRerun(RerunMode.CONTINUE_END, current, 0)
                    else -> startRerun(RerunMode.FRESH, "", 0)
                }
            }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    private fun startRerun(mode: RerunMode, base: String, cursor: Int) {
        val api = stt
        if (api == null) {
            Toast.makeText(this, R.string.ime_stt_unavailable, Toast.LENGTH_SHORT).show()
            return
        }
        TileRerunState.begin(mode, base, cursor)
        review = false
        // A debounced edit-sync from the review must not fire into the new session.
        mainHandler.removeCallbacks(syncClipboardRunnable)
        txtTranscript.isEnabled = false
        reviewActions.visibility = View.GONE
        txtHint.setText(R.string.tile_session_hint)
        if (mode == RerunMode.FRESH) {
            // «Начать заново»: the old text is gone the moment recording starts.
            revealTranscript("")
        }
        btnStop.setText(R.string.tile_session_stop)
        btnStop.isEnabled = true
        try {
            api.start(SttContract.SOURCE_TILE, DictatorPrefs.liveChunks(this))
        } catch (_: RemoteException) {
            TileRerunState.clear()
            Toast.makeText(this, R.string.ime_stt_unavailable, Toast.LENGTH_SHORT).show()
            finishSession()
        }
    }

    private fun onClearText() {
        revealTranscript("")
        syncClipboard("")
        Toast.makeText(this, R.string.tile_session_cleared, Toast.LENGTH_SHORT).show()
    }

    private fun syncClipboard(text: String) {
        if (text == lastClipboard) return
        lastClipboard = text
        val clipboard = getSystemService(ClipboardManager::class.java) ?: return
        if (text.isEmpty()) {
            clipboard.clearPrimaryClip()
        } else {
            clipboard.setPrimaryClip(ClipData.newPlainText("dictator", text))
        }
    }

    private val watcher =
        object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) =
                Unit

            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) =
                Unit

            override fun afterTextChanged(s: Editable?) {
                if (suppressWatcher || !review) return
                // Keep the clipboard in step with manual edits, debounced.
                mainHandler.removeCallbacks(syncClipboardRunnable)
                mainHandler.postDelayed(syncClipboardRunnable, CLIPBOARD_SYNC_DELAY_MS)
            }
        }

    private fun collapse() {
        if (!detachable || finishing) return
        finishing = true
        finish()
    }

    private fun requestStop() {
        if (review) {
            finishSession()
            return
        }
        btnStop.isEnabled = false
        btnCollapse.isEnabled = false
        txtStatus.setText(R.string.tile_session_transcribing)
        try {
            stt?.stop()
        } catch (_: RemoteException) {
            finishSession()
        }
    }

    private fun applyStatus(status: Int) {
        when (status) {
            SttContract.STATUS_RECORDING -> {
                txtStatus.setText(R.string.tile_session_recording)
                btnStop.setText(R.string.tile_session_stop)
                btnStop.isEnabled = true
                btnCollapse.isEnabled = detachable
                txtTranscript.isEnabled = false
                reviewActions.visibility = View.GONE
            }
            SttContract.STATUS_TRANSCRIBING -> {
                txtStatus.setText(R.string.tile_session_transcribing)
                btnStop.isEnabled = false
                btnCollapse.isEnabled = false
                txtTranscript.isEnabled = false
                reviewActions.visibility = View.GONE
            }
            else -> Unit
        }
    }

    private fun finishSession() {
        if (finishing) return
        mainHandler.removeCallbacks(syncClipboardRunnable)
        if (review) {
            // Flush a pending edit-sync so the clipboard matches what was on screen.
            syncClipboard(txtTranscript.text?.toString().orEmpty())
        }
        finishing = true
        finish()
    }

    override fun onDestroy() {
        mainHandler.removeCallbacks(syncClipboardRunnable)
        if (::txtTranscript.isInitialized) {
            txtTranscript.removeTextChangedListener(watcher)
        }
        if (bound) {
            try {
                unbindService(connection)
            } catch (_: IllegalArgumentException) {
            }
            bound = false
        }
        stt = null
        super.onDestroy()
    }

    companion object {
        private const val STATE_REVIEW = "review"
        private const val STATE_TRANSCRIPT = "transcript"
        private const val CLIPBOARD_SYNC_DELAY_MS = 600L
    }
}

/**
 * Re-record merge state, kept for the whole app process: collapsing the session
 * window destroys the activity while [:stt] keeps recording, and a new window
 * attaching to that session still has to merge with the text recorded before.
 */
internal object TileRerunState {
    var active = false
        private set
    var mode: RerunMode = RerunMode.FRESH
        private set
    var base = ""
        private set
    var cursor = 0
        private set

    fun begin(mode: RerunMode, base: String, cursor: Int) {
        this.mode = mode
        this.base = base
        this.cursor = cursor
        active = true
    }

    fun clear() {
        active = false
        mode = RerunMode.FRESH
        base = ""
        cursor = 0
    }
}
