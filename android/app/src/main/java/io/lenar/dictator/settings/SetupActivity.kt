package io.lenar.dictator.settings

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.View
import android.widget.TextView
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.appcompat.widget.SwitchCompat
import com.google.android.material.button.MaterialButton
import io.lenar.dictator.R

class SetupActivity : AppCompatActivity() {
    private lateinit var txtImeStatus: TextView
    private lateinit var txtMicStatus: TextView
    private lateinit var txtNotificationsStatus: TextView
    private lateinit var txtReady: TextView
    private lateinit var btnOpenImeSettings: MaterialButton
    private lateinit var btnGrantMic: MaterialButton
    private lateinit var btnGrantNotifications: MaterialButton
    private lateinit var labelNotifications: TextView
    private lateinit var switchReturnIme: SwitchCompat
    private lateinit var switchCloseSession: SwitchCompat
    private lateinit var switchShowTranscript: SwitchCompat
    private lateinit var switchLiveChunks: SwitchCompat
    private lateinit var txtVersion: TextView
    private lateinit var txtUpdateStatus: TextView
    private lateinit var btnCheckUpdate: MaterialButton
    private lateinit var btnDownloadUpdate: MaterialButton

    private var updateCheckInFlight = false
    private var releaseUrl = ""

    private val micPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) {
            refreshStatus()
        }

    private val notificationsPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) {
            refreshStatus()
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_setup)

        txtImeStatus = findViewById(R.id.txtImeStatus)
        txtMicStatus = findViewById(R.id.txtMicStatus)
        txtNotificationsStatus = findViewById(R.id.txtNotificationsStatus)
        txtReady = findViewById(R.id.txtReady)
        btnOpenImeSettings = findViewById(R.id.btnOpenImeSettings)
        btnGrantMic = findViewById(R.id.btnGrantMic)
        btnGrantNotifications = findViewById(R.id.btnGrantNotifications)
        labelNotifications = findViewById(R.id.labelNotifications)
        switchReturnIme = findViewById(R.id.switchReturnIme)
        switchCloseSession = findViewById(R.id.switchCloseSession)
        switchShowTranscript = findViewById(R.id.switchShowTranscript)
        switchLiveChunks = findViewById(R.id.switchLiveChunks)
        txtVersion = findViewById(R.id.txtVersion)
        txtUpdateStatus = findViewById(R.id.txtUpdateStatus)
        btnCheckUpdate = findViewById(R.id.btnCheckUpdate)
        btnDownloadUpdate = findViewById(R.id.btnDownloadUpdate)

        btnOpenImeSettings.setOnClickListener {
            startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS))
        }
        btnGrantMic.setOnClickListener {
            micPermission.launch(Manifest.permission.RECORD_AUDIO)
        }
        btnGrantNotifications.setOnClickListener {
            if (Build.VERSION.SDK_INT >= 33) {
                notificationsPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }
        btnCheckUpdate.setOnClickListener { checkForUpdates() }
        btnDownloadUpdate.setOnClickListener {
            if (releaseUrl.isNotEmpty()) {
                startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(releaseUrl)))
            }
        }

        switchReturnIme.isChecked = DictatorPrefs.returnToPreviousIme(this)
        switchReturnIme.setOnCheckedChangeListener { _, checked ->
            DictatorPrefs.setReturnToPreviousIme(this, checked)
        }
        switchCloseSession.isChecked = DictatorPrefs.closeSessionImmediately(this)
        switchCloseSession.setOnCheckedChangeListener { _, checked ->
            DictatorPrefs.setCloseSessionImmediately(this, checked)
        }
        switchShowTranscript.isChecked = DictatorPrefs.showTranscript(this)
        switchShowTranscript.setOnCheckedChangeListener { _, checked ->
            DictatorPrefs.setShowTranscript(this, checked)
        }
        switchLiveChunks.isChecked = DictatorPrefs.liveChunks(this)
        switchLiveChunks.setOnCheckedChangeListener { _, checked ->
            DictatorPrefs.setLiveChunks(this, checked)
        }
        txtVersion.text = getString(R.string.setup_version, appVersionName())

        if (Build.VERSION.SDK_INT < 33) {
            labelNotifications.visibility = View.GONE
            txtNotificationsStatus.visibility = View.GONE
            btnGrantNotifications.visibility = View.GONE
        }
    }

    override fun onResume() {
        super.onResume()
        refreshStatus()
    }

    private fun refreshStatus() {
        val imeOn = isDictatorImeEnabled()
        txtImeStatus.text =
            getString(if (imeOn) R.string.setup_ime_enabled else R.string.setup_ime_disabled)
        txtImeStatus.setTextColor(
            ContextCompat.getColor(this, if (imeOn) R.color.dictator_ok else R.color.dictator_warn),
        )

        val micOn = hasPermission(Manifest.permission.RECORD_AUDIO)
        txtMicStatus.text =
            getString(if (micOn) R.string.setup_mic_granted else R.string.setup_mic_denied)
        txtMicStatus.setTextColor(
            ContextCompat.getColor(this, if (micOn) R.color.dictator_ok else R.color.dictator_warn),
        )
        btnGrantMic.isEnabled = !micOn

        val notificationsOk =
            if (Build.VERSION.SDK_INT >= 33) {
                hasPermission(Manifest.permission.POST_NOTIFICATIONS)
            } else {
                true
            }
        if (Build.VERSION.SDK_INT >= 33) {
            txtNotificationsStatus.text =
                getString(
                    if (notificationsOk) {
                        R.string.setup_notifications_granted
                    } else {
                        R.string.setup_notifications_denied
                    },
                )
            txtNotificationsStatus.setTextColor(
                ContextCompat.getColor(
                    this,
                    if (notificationsOk) R.color.dictator_ok else R.color.dictator_warn,
                ),
            )
            btnGrantNotifications.isEnabled = !notificationsOk
        }

        val ready = SetupGate.isVoiceReady(this) &&
            (Build.VERSION.SDK_INT < 33 || hasPermission(Manifest.permission.POST_NOTIFICATIONS))
        txtReady.visibility = if (ready) View.VISIBLE else View.GONE
        DictatorPrefs.setSetupComplete(this, ready)
    }

    private fun isDictatorImeEnabled(): Boolean = SetupGate.isDictatorImeEnabled(this)

    /**
     * One GitHub API request per press; the network is never touched
     * automatically. Runs on a worker thread, results on the main thread.
     */
    private fun checkForUpdates() {
        if (updateCheckInFlight) return
        updateCheckInFlight = true
        btnCheckUpdate.isEnabled = false
        btnDownloadUpdate.visibility = View.GONE
        txtUpdateStatus.visibility = View.VISIBLE
        txtUpdateStatus.setTextColor(ContextCompat.getColor(this, R.color.setup_muted))
        txtUpdateStatus.text = getString(R.string.setup_update_checking)
        val currentVersion = appVersionName()
        Thread {
            val outcome = runCatching { UpdateChecker.check(currentVersion) }
            runOnUiThread {
                updateCheckInFlight = false
                btnCheckUpdate.isEnabled = true
                if (isFinishing || isDestroyed) return@runOnUiThread
                val result = outcome.getOrNull()
                val failure =
                    outcome.exceptionOrNull()?.message ?: getString(R.string.setup_update_failed)
                when {
                    result == null -> {
                        txtUpdateStatus.setTextColor(
                            ContextCompat.getColor(this, R.color.dictator_warn),
                        )
                        txtUpdateStatus.text = failure
                    }
                    result.available -> {
                        releaseUrl = result.url
                        txtUpdateStatus.setTextColor(
                            ContextCompat.getColor(this, R.color.dictator_ok),
                        )
                        txtUpdateStatus.text =
                            getString(R.string.setup_update_available, result.latest, result.current)
                        btnDownloadUpdate.text =
                            getString(R.string.setup_update_download, result.latest)
                        btnDownloadUpdate.visibility = View.VISIBLE
                    }
                    else -> {
                        releaseUrl = ""
                        txtUpdateStatus.setTextColor(
                            ContextCompat.getColor(this, R.color.setup_muted),
                        )
                        txtUpdateStatus.text =
                            getString(R.string.setup_update_current, result.current)
                    }
                }
            }
        }.start()
    }

    private fun hasPermission(permission: String): Boolean =
        ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED

    private fun appVersionName(): String {
        val info =
            if (Build.VERSION.SDK_INT >= 33) {
                packageManager.getPackageInfo(packageName, PackageManager.PackageInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                packageManager.getPackageInfo(packageName, 0)
            }
        return info.versionName ?: ""
    }
}
