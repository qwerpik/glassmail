package io.github.qwerpik.glassmail

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ProcessLifecycleOwner
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.util.Locale

internal object MailCheckBridge {
    init {
        System.loadLibrary("glassmail_lib")
    }

    @JvmStatic
    external fun checkMail(
        context: Context,
        configDir: String,
        dataDir: String,
        cacheDir: String,
        systemPolish: Boolean,
    ): Array<String>
}

class MailCheckWorker(
    appContext: Context,
    params: WorkerParameters,
) : CoroutineWorker(appContext, params) {
    override suspend fun doWork(): Result {
        val dataPath = applicationContext.dataDir.absolutePath
        val cachePath = applicationContext.cacheDir.absolutePath
        val systemPolish = Locale.getDefault().language.equals("pl", ignoreCase = true)

        val raw = withContext(Dispatchers.IO) {
            MailCheckBridge.checkMail(
                applicationContext,
                dataPath,
                dataPath,
                cachePath,
                systemPolish,
            )
        }

        if (raw.size <= 1) {
            return Result.success()
        }

        val inForeground = withContext(Dispatchers.Main) {
            ProcessLifecycleOwner.get().lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)
        }
        if (inForeground) {
            return Result.success()
        }

        val polish = raw[0] == "pl"
        val messages = raw.copyOfRange(1, raw.size)
        postNotification(messages, polish)
        return Result.success()
    }

    private fun postNotification(messages: Array<String>, polish: Boolean) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(applicationContext, Manifest.permission.POST_NOTIFICATIONS)
            != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }

        ensureChannel()

        val body = when (messages.size) {
            0 -> return
            1 -> messages[0]
            else -> if (polish) "Nowe wiadomości: ${messages.size}" else "${messages.size} new messages"
        }

        val intent = Intent(applicationContext, MainActivity::class.java).apply {
            action = Intent.ACTION_MAIN
            addCategory(Intent.CATEGORY_LAUNCHER)
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pendingIntent = PendingIntent.getActivity(
            applicationContext,
            NOTIFICATION_REQUEST_CODE,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        val notification = NotificationCompat.Builder(applicationContext, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("glassmail")
            .setContentText(body)
            .setContentIntent(pendingIntent)
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .build()

        val id = (System.currentTimeMillis() and 0x7fffffff).toInt().coerceAtLeast(1)
        NotificationManagerCompat.from(applicationContext).notify(id, notification)
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val manager = applicationContext.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            if (manager.getNotificationChannel(CHANNEL_ID) == null) {
                val channel = NotificationChannel(
                    CHANNEL_ID,
                    "New mail",
                    NotificationManager.IMPORTANCE_DEFAULT,
                )
                manager.createNotificationChannel(channel)
            }
        }
    }

    companion object {
        private const val CHANNEL_ID = "new_mail"
        private const val NOTIFICATION_REQUEST_CODE = 1001
    }
}
