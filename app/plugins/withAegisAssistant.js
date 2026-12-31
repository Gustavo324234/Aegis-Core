const {
  withAndroidManifest,
  withDangerousMod,
  withMainApplication,
  withMainActivity,
} = require('expo/config-plugins');
const fs = require('fs');
const path = require('path');

/**
 * Expo Config Plugin (EPIC 63 / CORE-415):
 * Configures Aegis as an Android Default Digital Assistant (`ACTION_ASSIST` / `VOICE_COMMAND`),
 * adds a `FOREGROUND_SERVICE_MICROPHONE` always-on service (`AegisVoiceForegroundService`),
 * and exposes `AegisAssistantModule` for 16kHz PCM breath-aware capture & background wake listening.
 */
function withAegisAssistant(config) {
  const isPlayStoreBuild =
    process.env.PLAY_STORE_BUILD === '1' || process.env.PLAY_STORE_BUILD === 'true';

  config = withAndroidManifest(config, (cfg) => {
    const manifest = cfg.modResults;
    const appPkg = manifest.manifest;

    const requiredPerms = [
      'android.permission.RECORD_AUDIO',
      'android.permission.FOREGROUND_SERVICE',
      'android.permission.FOREGROUND_SERVICE_MICROPHONE',
      'android.permission.WAKE_LOCK',
      'android.permission.POST_NOTIFICATIONS',
    ];
    if (!isPlayStoreBuild) {
      requiredPerms.push('android.permission.REQUEST_INSTALL_PACKAGES');
    }
    appPkg['uses-permission'] = appPkg['uses-permission'] || [];
    for (const perm of requiredPerms) {
      const exists = appPkg['uses-permission'].some(
        (item) => item.$ && item.$['android:name'] === perm
      );
      if (!exists) {
        appPkg['uses-permission'].push({ $: { 'android:name': perm } });
      }
    }

    const application = appPkg.application && appPkg.application[0];
    if (application) {
      application.$ = application.$ || {};
      if (isPlayStoreBuild) {
        application.$['android:usesCleartextTraffic'] = 'false';
      }
      application.activity = application.activity || [];
      const mainActivity = application.activity.find(
        (act) => act.$ && act.$['android:name'] === '.MainActivity'
      );
      if (mainActivity) {
        mainActivity['intent-filter'] = mainActivity['intent-filter'] || [];
        const ensureAssistAction = (actionName) => {
          const hasFilter = mainActivity['intent-filter'].some((f) =>
            (f.action || []).some((a) => a.$ && a.$['android:name'] === actionName)
          );
          if (!hasFilter) {
            mainActivity['intent-filter'].push({
              action: [{ $: { 'android:name': actionName } }],
              category: [{ $: { 'android:name': 'android.intent.category.DEFAULT' } }],
            });
          }
        };
        ensureAssistAction('android.intent.action.ASSIST');
        ensureAssistAction('android.intent.action.VOICE_COMMAND');
      }

      application.service = application.service || [];
      const serviceName = '.voice.AegisVoiceForegroundService';
      if (!application.service.some((s) => s.$ && s.$['android:name'] === serviceName)) {
        application.service.push({
          $: {
            'android:name': serviceName,
            'android:enabled': 'true',
            'android:exported': 'false',
            'android:foregroundServiceType': 'microphone',
          },
        });
      }

      const notifListenerName = '.voice.AegisNotificationListenerService';
      if (!application.service.some((s) => s.$ && s.$['android:name'] === notifListenerName)) {
        application.service.push({
          $: {
            'android:name': notifListenerName,
            'android:label': 'Aegis Notification Bridge',
            'android:permission': 'android.permission.BIND_NOTIFICATION_LISTENER_SERVICE',
            'android:exported': 'true',
          },
          'intent-filter': [
            {
              action: [{ $: { 'android:name': 'android.service.notification.NotificationListenerService' } }],
            },
          ],
        });
      }

      if (!isPlayStoreBuild) {
        application.provider = application.provider || [];
        const providerAuth = '${applicationId}.aegis.fileprovider';
        const hasProvider = application.provider.some(
          (p) => p.$ && p.$['android:authorities'] === providerAuth
        );
        if (!hasProvider) {
          application.provider.push({
            $: {
              'android:name': 'androidx.core.content.FileProvider',
              'android:authorities': providerAuth,
              'android:exported': 'false',
              'android:grantUriPermissions': 'true',
            },
            'meta-data': [
              {
                $: {
                  'android:name': 'android.support.FILE_PROVIDER_PATHS',
                  'android:resource': '@xml/aegis_updater_paths',
                },
              },
            ],
          });
        }
      }
    }
    return cfg;
  });

  config = withMainActivity(config, (cfg) => {
    let contents = cfg.modResults.contents;
    if (!contents.includes('AegisAssistantModule')) {
      contents = contents.replace(
        'import android.os.Bundle',
        'import android.content.Intent\nimport android.os.Bundle\nimport io.aegis.app.voice.AegisAssistantModule'
      );
      if (!contents.includes('override fun onNewIntent')) {
        contents = contents.replace(
          'override fun onCreate(savedInstanceState: Bundle?) {',
          `override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    AegisAssistantModule.handleLaunchIntent(intent)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    AegisAssistantModule.handleLaunchIntent(intent)`
        );
      }
    }
    cfg.modResults.contents = contents;
    return cfg;
  });

  config = withMainApplication(config, (cfg) => {
    let contents = cfg.modResults.contents;
    const importLine = 'import io.aegis.app.voice.AegisAssistantPackage';
    if (!contents.includes(importLine)) {
      contents = contents.replace(
        'import expo.modules.ApplicationLifecycleDispatcher',
        `import expo.modules.ApplicationLifecycleDispatcher\n${importLine}`
      );
      if (contents.includes('packages.apply {')) {
        contents = contents.replace(
          'packages.apply {',
          'packages.apply {\n              add(AegisAssistantPackage())'
        );
      } else if (contents.includes('return packages')) {
        contents = contents.replace(
          'return packages',
          'packages.add(AegisAssistantPackage())\n            return packages'
        );
      }
    }
    cfg.modResults.contents = contents;
    return cfg;
  });

  config = withDangerousMod(config, [
    'android',
    async (cfg) => {
      const voiceDir = path.join(
        cfg.modRequest.platformProjectRoot,
        'app/src/main/java/io/aegis/app/voice'
      );
      fs.mkdirSync(voiceDir, { recursive: true });

      fs.writeFileSync(path.join(voiceDir, 'AegisAssistantPackage.kt'), KOTLIN_PACKAGE);
      fs.writeFileSync(
        path.join(voiceDir, 'AegisAssistantModule.kt'),
        KOTLIN_MODULE.replace(
          /__AEGIS_SUPPORTS_IN_APP_UPDATE__/g,
          isPlayStoreBuild ? 'false' : 'true'
        )
      );
      fs.writeFileSync(path.join(voiceDir, 'AegisVoiceForegroundService.kt'), KOTLIN_SERVICE);
      fs.writeFileSync(
        path.join(voiceDir, 'AegisNotificationListenerService.kt'),
        KOTLIN_NOTIFICATION_LISTENER
      );

      if (!isPlayStoreBuild) {
        const xmlDir = path.join(
          cfg.modRequest.platformProjectRoot,
          'app/src/main/res/xml'
        );
        fs.mkdirSync(xmlDir, { recursive: true });
        fs.writeFileSync(
          path.join(xmlDir, 'aegis_updater_paths.xml'),
          UPDATER_PATHS_XML
        );
      }
      return cfg;
    },
  ]);

  return config;
}

const KOTLIN_PACKAGE = `package io.aegis.app.voice

import com.facebook.react.ReactPackage
import com.facebook.react.bridge.NativeModule
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.uimanager.ViewManager

class AegisAssistantPackage : ReactPackage {
  override fun createNativeModules(reactContext: ReactApplicationContext): List<NativeModule> =
    listOf(AegisAssistantModule(reactContext))

  override fun createViewManagers(reactContext: ReactApplicationContext): List<ViewManager<*, *>> =
    emptyList()
}
`;

const KOTLIN_MODULE = `package io.aegis.app.voice

import android.annotation.SuppressLint
import android.content.Intent
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Build
import android.provider.Settings
import android.util.Base64
import androidx.core.content.FileProvider
import com.facebook.react.bridge.Arguments
import com.facebook.react.bridge.Promise
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.bridge.ReactContextBaseJavaModule
import com.facebook.react.bridge.ReactMethod
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlin.concurrent.thread
import kotlin.math.sqrt

class AegisAssistantModule(private val reactCtx: ReactApplicationContext) :
  ReactContextBaseJavaModule(reactCtx) {

  init {
    activeReactContext = reactCtx
  }

  override fun getName(): String = "AegisAssistantModule"

  companion object {
    @Volatile
    var activeReactContext: ReactApplicationContext? = null
    @Volatile
    var pendingAssistTrigger: Boolean = false
    @Volatile
    var pendingVoiceCommand: String? = null

    fun emitCapturedNotification(pkg: String, label: String, title: String, body: String, postedAt: Long, key: String) {
      val ctx = activeReactContext ?: return
      if (!ctx.hasActiveReactInstance()) return
      val map = Arguments.createMap().apply {
        putString("package_name", pkg)
        putString("app_label", label)
        putString("title", title)
        putString("body", body)
        putDouble("posted_at_ms", postedAt.toDouble())
        putString("dedup_key", key)
      }
      ctx
        .getJSModule(com.facebook.react.modules.core.DeviceEventManagerModule.RCTDeviceEventEmitter::class.java)
        .emit("AegisNotificationCaptured", map)
    }

    fun handleLaunchIntent(intent: Intent?) {
      val cmd = intent?.getStringExtra("aegis_voice_command")?.trim()
      if (!cmd.isNullOrEmpty()) {
        pendingVoiceCommand = cmd
        intent?.removeExtra("aegis_voice_command")
      }
      val action = intent?.action ?: return
      if (action == Intent.ACTION_ASSIST || action == Intent.ACTION_VOICE_COMMAND) {
        pendingAssistTrigger = true
      }
    }
  }

  @ReactMethod
  fun openAssistantSettings(promise: Promise) {
    try {
      val intent = Intent(Settings.ACTION_VOICE_INPUT_SETTINGS).apply {
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      }
      reactCtx.startActivity(intent)
      promise.resolve(true)
    } catch (e: Exception) {
      promise.reject("ERR_SETTINGS", e)
    }
  }

  @ReactMethod
  fun consumeAssistLaunchTrigger(promise: Promise) {
    val triggered = pendingAssistTrigger
    pendingAssistTrigger = false
    promise.resolve(triggered)
  }

  @ReactMethod
  fun consumePendingVoiceCommand(promise: Promise) {
    val cmd = pendingVoiceCommand
    pendingVoiceCommand = null
    promise.resolve(cmd)
  }

  @ReactMethod
  fun startContinuousListening(
    serverUrl: String,
    tenantId: String,
    sessionKey: String,
    agentName: String,
    hangoverMs: Int,
    userGender: String?,
    personaTone: String?,
    promise: Promise
  ) {
    try {
      val intent = Intent(reactCtx, AegisVoiceForegroundService::class.java).apply {
        action = AegisVoiceForegroundService.ACTION_START
        putExtra("serverUrl", serverUrl)
        putExtra("tenantId", tenantId)
        putExtra("sessionKey", sessionKey)
        putExtra("agentName", agentName)
        putExtra("hangoverMs", hangoverMs)
        putExtra("userGender", userGender ?: "neutral")
        putExtra("personaTone", personaTone ?: "cordial")
      }
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        reactCtx.startForegroundService(intent)
      } else {
        reactCtx.startService(intent)
      }
      promise.resolve(true)
    } catch (e: Exception) {
      promise.reject("ERR_START_SERVICE", e)
    }
  }

  @ReactMethod
  fun stopContinuousListening(promise: Promise) {
    try {
      val intent = Intent(reactCtx, AegisVoiceForegroundService::class.java).apply {
        action = AegisVoiceForegroundService.ACTION_STOP
      }
      reactCtx.startService(intent)
      promise.resolve(true)
    } catch (e: Exception) {
      promise.reject("ERR_STOP_SERVICE", e)
    }
  }

  @ReactMethod
  fun isContinuousListening(promise: Promise) {
    promise.resolve(AegisVoiceForegroundService.isRunning)
  }

  @ReactMethod
  fun getAppVersionInfo(promise: Promise) {
    try {
      val pm = reactCtx.packageManager
      val pInfo = pm.getPackageInfo(reactCtx.packageName, 0)
      val code = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        pInfo.longVersionCode.toDouble()
      } else {
        @Suppress("DEPRECATION")
        pInfo.versionCode.toDouble()
      }
      val map = Arguments.createMap().apply {
        putString("versionName", pInfo.versionName ?: "1.0.0")
        putDouble("versionCode", code)
        putBoolean("supportsInAppUpdate", __AEGIS_SUPPORTS_IN_APP_UPDATE__)
      }
      promise.resolve(map)
    } catch (e: Exception) {
      promise.reject("ERR_VERSION", e)
    }
  }

  @ReactMethod
  fun downloadAndInstallApk(apkUrl: String, expectedSha256: String?, promise: Promise) {
    if (!__AEGIS_SUPPORTS_IN_APP_UPDATE__) {
      promise.reject("ERR_PLAY_BUILD", "Play Store build uses Google Play updates.")
      return
    }
    thread(start = true) {
      try {
        val expectedClean = expectedSha256?.trim()?.lowercase() ?: ""
        if (!Regex("^[0-9a-f]{64}$").matches(expectedClean)) {
          promise.reject("ERR_MISSING_CHECKSUM", "Missing or invalid SHA-256 checksum; aborting APK install.")
          return@thread
        }
        val allowedHosts = setOf(
          "github.com",
          "objects.githubusercontent.com",
          "release-assets.githubusercontent.com"
        )
        var currentUrl = apkUrl
        var conn: HttpURLConnection? = null
        for (hop in 0..5) {
          val parsedUrl = URL(currentUrl)
          if (!parsedUrl.protocol.equals("https", ignoreCase = true) ||
              !allowedHosts.contains(parsedUrl.host.lowercase())) {
            promise.reject("ERR_UNTRUSTED_HOST", "Blocked APK download from untrusted URL.")
            return@thread
          }
          val candidate = (parsedUrl.openConnection() as HttpURLConnection).apply {
            instanceFollowRedirects = false
            connectTimeout = 15000
            readTimeout = 60000
            requestMethod = "GET"
          }
          val status = candidate.responseCode
          if (status in 300..399) {
            val loc = candidate.getHeaderField("Location")
            candidate.disconnect()
            if (loc.isNullOrBlank()) {
              promise.reject("ERR_REDIRECT", "Redirect without Location header")
              return@thread
            }
            currentUrl = URL(parsedUrl, loc).toString()
            continue
          }
          conn = candidate
          break
        }

        val activeConn = conn ?: run {
          promise.reject("ERR_DOWNLOAD", "Too many redirects")
          return@thread
        }
        if (activeConn.responseCode !in 200..299) {
          val code = activeConn.responseCode
          activeConn.disconnect()
          promise.reject("ERR_HTTP", "Failed to download APK: HTTP " + code)
          return@thread
        }

        val updatesDir = File(reactCtx.cacheDir, "updates").apply { mkdirs() }
        val apkFile = File(updatesDir, "aegis-update.apk")
        val digest = MessageDigest.getInstance("SHA-256")
        val buf = ByteArray(16384)

        activeConn.inputStream.use { input ->
          FileOutputStream(apkFile).use { output ->
            while (true) {
              val n = input.read(buf)
              if (n <= 0) break
              digest.update(buf, 0, n)
              output.write(buf, 0, n)
            }
          }
        }
        activeConn.disconnect()

        val actualSha = digest.digest().joinToString("") { "%02x".format(it) }
        if (actualSha != expectedClean) {
          apkFile.delete()
          promise.reject(
            "ERR_CHECKSUM_MISMATCH",
            "SHA-256 mismatch: expected " + expectedClean + ", got " + actualSha
          )
          return@thread
        }

        val contentUri = FileProvider.getUriForFile(
          reactCtx,
          reactCtx.packageName + ".aegis.fileprovider",
          apkFile
        )
        val installIntent = Intent(Intent.ACTION_VIEW).apply {
          setDataAndType(contentUri, "application/vnd.android.package-archive")
          addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        reactCtx.startActivity(installIntent)
        promise.resolve(actualSha)
      } catch (e: Exception) {
        promise.reject("ERR_INSTALL_APK", e)
      }
    }
  }

  /**
   * Captures a single 16 kHz PCM16 mono utterance with adaptive VAD and breath-tolerant
   * hangover (hangoverMs), or a fixed sample when fixedDurationMs > 0 for voice enrollment.
   */
  @SuppressLint("MissingPermission")
  @ReactMethod
  fun recordPcm16Utterance(
    hangoverMs: Int,
    fixedDurationMs: Int,
    promise: Promise
  ) {
    thread(start = true) {
      val sampleRate = 16000
      val frameSamples = 480 // 30ms
      val minBuf = AudioRecord.getMinBufferSize(
        sampleRate,
        AudioFormat.CHANNEL_IN_MONO,
        AudioFormat.ENCODING_PCM_16BIT
      ).coerceAtLeast(frameSamples * 4)

      val recorder = AudioRecord(
        MediaRecorder.AudioSource.VOICE_RECOGNITION,
        sampleRate,
        AudioFormat.CHANNEL_IN_MONO,
        AudioFormat.ENCODING_PCM_16BIT,
        minBuf
      )
      if (recorder.state != AudioRecord.STATE_INITIALIZED) {
        recorder.release()
        promise.reject("ERR_MIC_INIT", "AudioRecord initialization failed")
        return@thread
      }

      try {
        val pcmBuf = ShortArray(frameSamples)
        val preRoll = ArrayDeque<ByteArray>()
        val maxPreFrames = 17 // ~500ms
        val out = ByteArrayOutputStream()

        var hasSpoken = fixedDurationMs > 0
        var noiseEma = 0.008
        var speechStreak = 0
        val startedAt = System.currentTimeMillis()
        var lastSpeechAt = startedAt

        recorder.startRecording()

        while (true) {
          val read = recorder.read(pcmBuf, 0, frameSamples)
          if (read <= 0) continue

          val bytes = ByteArray(read * 2)
          var sq = 0.0
          for (i in 0 until read) {
            val s = pcmBuf[i]
            val norm = s / 32768.0
            sq += norm * norm
            bytes[2 * i] = (s.toInt() and 0xff).toByte()
            bytes[2 * i + 1] = ((s.toInt() shr 8) and 0xff).toByte()
          }
          val rms = sqrt(sq / read.coerceAtLeast(1))
          val now = System.currentTimeMillis()

          if (fixedDurationMs > 0) {
            out.write(bytes)
            if (now - startedAt >= fixedDurationMs) break
            continue
          }

          val threshold = maxOf(0.015, noiseEma * 2.4)
          if (!hasSpoken) {
            if (preRoll.size >= maxPreFrames) preRoll.removeFirst()
            preRoll.addLast(bytes)
            if (rms > threshold) {
              speechStreak++
              if (speechStreak >= 2) {
                hasSpoken = true
                lastSpeechAt = now
                for (chunk in preRoll) out.write(chunk)
              }
            } else {
              speechStreak = 0
              noiseEma = noiseEma * 0.95 + rms * 0.05
              if (now - startedAt >= 10000) break
            }
          } else {
            out.write(bytes)
            if (rms > threshold * 0.85) {
              lastSpeechAt = now
            }
            if (now - lastSpeechAt >= hangoverMs || now - startedAt >= 40000) {
              break
            }
          }
        }

        val raw = out.toByteArray()
        val result = Arguments.createMap().apply {
          putString("pcmB64", Base64.encodeToString(raw, Base64.NO_WRAP))
          putInt("sampleRate", sampleRate)
          putBoolean("hadSpeech", hasSpoken && raw.size >= 3200)
        }
        promise.resolve(result)
      } catch (e: Exception) {
        promise.reject("ERR_CAPTURE", e)
      } finally {
        try {
          recorder.stop()
        } catch (_: Exception) {
        }
        recorder.release()
      }
    }
  }

  @ReactMethod
  fun openNotificationListenerSettings(promise: Promise) {
    try {
      val intent = Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS).apply {
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      }
      reactCtx.startActivity(intent)
      promise.resolve(true)
    } catch (e: Exception) {
      promise.resolve(false)
    }
  }
}
`;

const KOTLIN_SERVICE = `package io.aegis.app.voice

import android.annotation.SuppressLint
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.util.Base64
import androidx.core.app.NotificationCompat
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.text.Normalizer
import java.util.Locale
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlin.math.sqrt

class AegisVoiceForegroundService : Service(), TextToSpeech.OnInitListener {

  companion object {
    const val ACTION_START = "io.aegis.app.voice.START"
    const val ACTION_STOP = "io.aegis.app.voice.STOP"
    private const val CHANNEL_ID = "aegis_voice_always_on"
    private const val NOTIF_ID = 6301
    @Volatile
    var isRunning: Boolean = false
  }

  private val loopActive = AtomicBoolean(false)
  private val ttsBusy = AtomicBoolean(false)
  private var tts: TextToSpeech? = null
  private var ttsReady = false
  @Volatile private var userGender: String = "neutral"
  @Volatile private var personaTone: String = "cordial"
  @Volatile private var lastGreeting: String = ""
  @Volatile private var lastFarewell: String = ""
  @Volatile private var activeTtsLatch: CountDownLatch? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    tts = TextToSpeech(applicationContext, this).apply {
      setOnUtteranceProgressListener(object : UtteranceProgressListener() {
        override fun onStart(utteranceId: String?) {}
        override fun onDone(utteranceId: String?) {
          activeTtsLatch?.countDown()
        }
        @Deprecated("Deprecated in Java")
        override fun onError(utteranceId: String?) {
          activeTtsLatch?.countDown()
        }
      })
    }
  }

  override fun onInit(status: Int) {
    if (status == TextToSpeech.SUCCESS) {
      tts?.language = Locale("es", "AR")
      ttsReady = true
    }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == ACTION_STOP) {
      loopActive.set(false)
      isRunning = false
      stopForeground(STOP_FOREGROUND_REMOVE)
      stopSelf()
      return START_NOT_STICKY
    }

    val serverUrl = intent?.getStringExtra("serverUrl") ?: return START_NOT_STICKY
    val tenantId = intent.getStringExtra("tenantId") ?: return START_NOT_STICKY
    val sessionKey = intent.getStringExtra("sessionKey") ?: return START_NOT_STICKY
    val agentName = intent.getStringExtra("agentName") ?: "Aegis"
    val hangoverMs = intent.getIntExtra("hangoverMs", 2400)
    userGender = intent.getStringExtra("userGender") ?: "neutral"
    personaTone = intent.getStringExtra("personaTone") ?: "cordial"

    ensureNotificationChannel()
    val launchIntent = packageManager.getLaunchIntentForPackage(packageName)
      ?: Intent(this, io.aegis.app.MainActivity::class.java)
    val pi = PendingIntent.getActivity(
      this,
      0,
      launchIntent,
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    )
    val notif = NotificationCompat.Builder(this, CHANNEL_ID)
      .setContentTitle("Aegis atento")
      .setContentText("Decí \\"$agentName escuchame\\" en cualquier momento")
      .setSmallIcon(android.R.drawable.ic_btn_speak_now)
      .setOngoing(true)
      .setContentIntent(pi)
      .build()

    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      startForeground(
        NOTIF_ID,
        notif,
        ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
      )
    } else {
      startForeground(NOTIF_ID, notif)
    }

    if (loopActive.compareAndSet(false, true)) {
      isRunning = true
      thread(start = true) {
        runListenLoop(serverUrl.trimEnd('/'), tenantId, sessionKey, hangoverMs)
      }
    }
    return START_STICKY
  }

  @SuppressLint("MissingPermission")
  private fun runListenLoop(
    baseUrl: String,
    tenantId: String,
    sessionKey: String,
    hangoverMs: Int
  ) {
    val sampleRate = 16000
    val frameSamples = 480
    val minBuf = AudioRecord.getMinBufferSize(
      sampleRate,
      AudioFormat.CHANNEL_IN_MONO,
      AudioFormat.ENCODING_PCM_16BIT
    ).coerceAtLeast(frameSamples * 4)

    val recorder = AudioRecord(
      MediaRecorder.AudioSource.VOICE_RECOGNITION,
      sampleRate,
      AudioFormat.CHANNEL_IN_MONO,
      AudioFormat.ENCODING_PCM_16BIT,
      minBuf
    )
    if (recorder.state != AudioRecord.STATE_INITIALIZED) {
      recorder.release()
      loopActive.set(false)
      isRunning = false
      stopSelf()
      return
    }

    val pcmBuf = ShortArray(frameSamples)
    val preRoll = ArrayDeque<ByteArray>()
    val speechBuf = ByteArrayOutputStream()
    var inSpeech = false
    var noiseEma = 0.008
    var streak = 0
    var speechStartAt = 0L
    var lastSpeechAt = 0L
    var followupUntil = 0L

    recorder.startRecording()
    try {
      while (loopActive.get()) {
        val read = recorder.read(pcmBuf, 0, frameSamples)
        if (read <= 0) continue
        if (ttsBusy.get()) {
          inSpeech = false
          speechBuf.reset()
          continue
        }

        val bytes = ByteArray(read * 2)
        var sq = 0.0
        for (i in 0 until read) {
          val s = pcmBuf[i]
          val n = s / 32768.0
          sq += n * n
          bytes[2 * i] = (s.toInt() and 0xff).toByte()
          bytes[2 * i + 1] = ((s.toInt() shr 8) and 0xff).toByte()
        }
        val rms = sqrt(sq / read.coerceAtLeast(1))
        val threshold = maxOf(0.015, noiseEma * 2.5)
        val now = System.currentTimeMillis()
        val inFollowup = now < followupUntil

        if (!inSpeech) {
          if (preRoll.size >= 17) preRoll.removeFirst()
          preRoll.addLast(bytes)
          if (rms > threshold) {
            streak++
            if (streak >= 2) {
              inSpeech = true
              speechStartAt = now
              lastSpeechAt = now
              speechBuf.reset()
              for (c in preRoll) speechBuf.write(c)
            }
          } else {
            streak = 0
            noiseEma = noiseEma * 0.95 + rms * 0.05
          }
        } else {
          speechBuf.write(bytes)
          if (rms > threshold * 0.85) lastSpeechAt = now
          val activeHangover = if (inFollowup) hangoverMs else 1400
          if (now - lastSpeechAt >= activeHangover || now - speechStartAt >= 30000) {
            val payload = speechBuf.toByteArray()
            inSpeech = false
            streak = 0
            speechBuf.reset()
            if (payload.size >= 14400) {
              val mode = if (inFollowup) "followup" else "wakeword"
              val res = postUtterance(baseUrl, tenantId, sessionKey, payload, mode)
              if (res != null && res.optBoolean("accepted", false)) {
                if (res.optBoolean("wake_only", false)) {
                  speakBlocking(pickWakeGreeting(userGender, personaTone))
                  followupUntil = System.currentTimeMillis() + 10000L
                } else {
                  val cmd = res.optString("command", "").trim()
                  if (cmd.isNotEmpty()) {
                    if (inFollowup && isFarewellUtterance(cmd)) {
                      speakBlocking(pickWakeFarewell(userGender, personaTone))
                      followupUntil = 0L
                    } else {
                      // Launch main app intent with prompt or notify backend chat
                      openOrDispatchCommand(baseUrl, tenantId, sessionKey, cmd)
                      followupUntil = System.currentTimeMillis() + 8000L
                    }
                  }
                }
              }
            }
          }
        }
      }
    } finally {
      try {
        recorder.stop()
      } catch (_: Exception) {
      }
      recorder.release()
    }
  }

  private fun postUtterance(
    baseUrl: String,
    tenantId: String,
    sessionKey: String,
    pcm: ByteArray,
    mode: String
  ): JSONObject? {
    return try {
      val conn = (URL("$baseUrl/api/siren/utterance").openConnection() as HttpURLConnection).apply {
        requestMethod = "POST"
        connectTimeout = 8000
        readTimeout = 20000
        doOutput = true
        setRequestProperty("Content-Type", "application/json")
        setRequestProperty("x-citadel-tenant", tenantId)
        setRequestProperty("x-citadel-key", sessionKey)
      }
      val body = JSONObject().apply {
        put("pcm_b64", Base64.encodeToString(pcm, Base64.NO_WRAP))
        put("sample_rate", 16000)
        put("mode", mode)
        put("lang", "es-AR")
      }.toString()
      conn.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
      if (conn.responseCode in 200..299) {
        JSONObject(conn.inputStream.bufferedReader().readText())
      } else null
    } catch (_: Exception) {
      null
    }
  }

  private fun speakBlocking(text: String) {
    if (!ttsReady || text.isBlank()) return
    ttsBusy.set(true)
    val latch = CountDownLatch(1)
    activeTtsLatch = latch
    try {
      val params = Bundle()
      val uid = "aegis_\${System.currentTimeMillis()}"
      tts?.speak(text, TextToSpeech.QUEUE_FLUSH, params, uid)
      latch.await(4500, TimeUnit.MILLISECONDS)
    } catch (_: Exception) {
    } finally {
      activeTtsLatch = null
      ttsBusy.set(false)
    }
  }

  private fun pickNonRepeating(pool: List<String>, lastValue: String): String {
    if (pool.isEmpty()) return ""
    if (pool.size == 1) return pool[0]
    val candidates = pool.filter { it != lastValue }
    return candidates.randomOrNull() ?: pool[0]
  }

  private fun pickWakeGreeting(gender: String, tone: String): String {
    val pool = when (tone) {
      "warm" -> when (gender) {
        "male", "female" -> listOf("¡Sí! ¿Qué necesitás?", "¡Acá estoy! Decime.", "¿En qué te doy una mano?", "Te escucho, decime.", "¡Hola! ¿Qué hacemos hoy?")
        else -> listOf("¡Sí! ¿Qué necesitás?", "¡Acá estoy! Decime.", "¿En qué te ayudo?", "Te escucho.", "¿Qué tal? Decime.")
      }
      "direct" -> when (gender) {
        "male" -> listOf("¡Sí, señor! Decime.", "Te escucho.", "¿Qué necesitás?", "Adelante, señor.", "Listo, te escucho.")
        "female" -> listOf("¡Sí, señora! Decime.", "Te escucho.", "¿Qué necesitás?", "Adelante, señora.", "Listo, te escucho.")
        else -> listOf("¡Sí! Decime.", "Te escucho.", "¿Qué necesitás?", "Adelante.", "Listo, te escucho.")
      }
      else -> when (gender) {
        "male" -> listOf("¡Sí, señor!", "¿En qué le puedo ayudar, señor?", "A sus órdenes, señor.", "Dígame, señor.", "Lo escucho, señor.")
        "female" -> listOf("¡Sí, señora!", "¿En qué le puedo ayudar, señora?", "A sus órdenes, señora.", "Dígame, señora.", "La escucho, señora.")
        else -> listOf("¡Sí! ¿En qué le puedo ayudar?", "A sus órdenes.", "Dígame, lo escucho.", "¿Qué necesita?", "Aquí estoy, dígame.")
      }
    }
    val chosen = pickNonRepeating(pool, lastGreeting)
    lastGreeting = chosen
    return chosen
  }

  private fun pickWakeFarewell(gender: String, tone: String): String {
    val pool = when (tone) {
      "warm" -> when (gender) {
        "male", "female" -> listOf("¡De nada!", "¡Un placer!", "¡Cuando quieras!", "¡Para eso estoy!", "¡Nos vemos! Avisame si necesitás algo más.")
        else -> listOf("¡De nada!", "¡Un placer!", "¡Cuando quieras!", "¡Para eso estoy!", "Avisame cuando necesites algo más.")
      }
      "direct" -> when (gender) {
        "male" -> listOf("¡De nada, señor!", "Listo, señor.", "Un placer.", "Cuando quieras.")
        "female" -> listOf("¡De nada, señora!", "Listo, señora.", "Un placer.", "Cuando quieras.")
        else -> listOf("¡De nada!", "Listo.", "Un placer.", "Cuando quieras.")
      }
      else -> when (gender) {
        "male" -> listOf("¡De nada, señor!", "Un placer ayudarle, señor.", "Para servirle, señor.", "Cuando guste, señor.", "A su disposición, señor.")
        "female" -> listOf("¡De nada, señora!", "Un placer ayudarle, señora.", "Para servirle, señora.", "Cuando guste, señora.", "A su disposición, señora.")
        else -> listOf("¡De nada!", "Un placer ayudarle.", "Para servirle.", "Cuando guste.", "A su disposición.")
      }
    }
    val chosen = pickNonRepeating(pool, lastFarewell)
    lastFarewell = chosen
    return chosen
  }

  private fun isFarewellUtterance(text: String): Boolean {
    val exactSet = setOf(
      "gracias", "muchas gracias", "mil gracias", "muchisimas gracias", "te agradezco",
      "ok gracias", "dale gracias", "bueno gracias", "perfecto gracias", "genial gracias",
      "listo gracias", "vale gracias", "listo", "eso es todo", "nada mas", "ya esta",
      "por ahora nada mas", "chau", "chao", "adios", "hasta luego", "nos vemos",
      "thanks", "thank you", "thank you very much", "bye", "goodbye"
    )
    val nfd = Normalizer.normalize(text.lowercase(), Normalizer.Form.NFD)
    val normalized = nfd
      .replace(Regex("[\\\\u0300-\\\\u036f]"), "")
      .replace(Regex("[^\\\\w\\\\s]"), " ")
      .replace(Regex("\\\\s+"), " ")
      .trim()
    if (normalized.isEmpty()) return false
    if (exactSet.contains(normalized)) return true
    val withoutTail = normalized
      .replace(Regex("\\\\b(por todo|amigo|amiga|aegis|senor|senora)\\\\b"), "")
      .replace(Regex("\\\\s+"), " ")
      .trim()
    return exactSet.contains(withoutTail)
  }

  private fun openOrDispatchCommand(
    baseUrl: String,
    tenantId: String,
    sessionKey: String,
    command: String
  ) {
    // Open MainActivity carrying pending command or use TTS confirmation
    val launch = packageManager.getLaunchIntentForPackage(packageName)?.apply {
      addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
      putExtra("aegis_voice_command", command)
    }
    speakBlocking("Entendido.")
    if (launch != null) {
      startActivity(launch)
    }
  }

  private fun ensureNotificationChannel() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val nm = getSystemService(NotificationManager::class.java)
      val channel = NotificationChannel(
        CHANNEL_ID,
        "Aegis Escucha Continua",
        NotificationManager.IMPORTANCE_LOW
      )
      nm?.createNotificationChannel(channel)
    }
  }

  override fun onDestroy() {
    loopActive.set(false)
    isRunning = false
    tts?.stop()
    tts?.shutdown()
    super.onDestroy()
  }
}
`;

const KOTLIN_NOTIFICATION_LISTENER = `package io.aegis.app.voice

import android.app.Notification
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification

class AegisNotificationListenerService : NotificationListenerService() {
  override fun onNotificationPosted(sbn: StatusBarNotification?) {
    if (sbn == null) return
    val pkg = sbn.packageName ?: return
    if (pkg.startsWith("com.aegis") || pkg.startsWith("io.aegis")) return
    val flags = sbn.notification?.flags ?: 0
    if ((flags and Notification.FLAG_ONGOING_EVENT) != 0) return
    if ((flags and Notification.FLAG_GROUP_SUMMARY) != 0) return

    val extras = sbn.notification?.extras ?: return
    val title = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString()?.trim() ?: ""
    val text = extras.getCharSequence(Notification.EXTRA_TEXT)?.toString()?.trim() ?: ""
    if (title.isEmpty() && text.isEmpty()) return

    val appLabel = try {
      val pm = applicationContext.packageManager
      val info = pm.getApplicationInfo(pkg, 0)
      pm.getApplicationLabel(info).toString()
    } catch (_: Exception) {
      pkg
    }
    val dedupKey = "\${pkg}:\${sbn.id}:\${sbn.postTime}"
    AegisAssistantModule.emitCapturedNotification(pkg, appLabel, title, text, sbn.postTime, dedupKey)
  }
}
`;

const UPDATER_PATHS_XML = `<?xml version="1.0" encoding="utf-8"?>
<paths xmlns:android="http://schemas.android.com/apk/res/android">
  <cache-path name="aegis_updates" path="updates/" />
</paths>
`;

module.exports = withAegisAssistant;
