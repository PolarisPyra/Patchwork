package dev.patchwork.ade.android

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings

/** Opt in from Settings. Android owns the channel, permission and alert preferences. */
internal object ChatNotifications {
    private const val CHANNEL = "chat_activity"
    private const val REQUEST_NOTIFICATIONS = 4

    fun configure(owner: Activity) {
        val manager = owner.getSystemService(NotificationManager::class.java)
        val first = manager.getNotificationChannel(CHANNEL) == null
        if (first) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL, "Chat activity", NotificationManager.IMPORTANCE_DEFAULT)
            )
        }
        if (first && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            owner.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            owner.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQUEST_NOTIFICATIONS)
            return
        }
        val settings = if (manager.areNotificationsEnabled()) {
            Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_CHANNEL_ID, CHANNEL)
        } else {
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
        }
        owner.startActivity(settings.putExtra(Settings.EXTRA_APP_PACKAGE, owner.packageName))
    }

    fun show(owner: Activity, message: String) {
        val manager = owner.getSystemService(NotificationManager::class.java)
        if (!manager.areNotificationsEnabled()) return
        val channel = manager.getNotificationChannel(CHANNEL) ?: return
        if (channel.importance == NotificationManager.IMPORTANCE_NONE) return
        val open = PendingIntent.getActivity(
            owner, 0, Intent(owner, PatchworkActivity::class.java), PendingIntent.FLAG_IMMUTABLE
        )
        val notification = Notification.Builder(owner, CHANNEL)
            .setSmallIcon(R.drawable.ic_launcher_monochrome)
            .setContentTitle(owner.applicationInfo.loadLabel(owner.packageManager))
            .setContentText(message)
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        manager.notify(message, 0, notification)
    }
}
