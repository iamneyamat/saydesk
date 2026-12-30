package com.neyamat.remote_pc_agent

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.view.View
import android.widget.RemoteViews
import java.security.MessageDigest
import java.util.UUID

/**
 * The home-screen widget: Talk, Screen, and the first three buttons the
 * person made. A tap opens the app, which does the rest.
 */
class PadWidget : AppWidgetProvider() {

    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        manager.updateAppWidget(ids, views(context))
    }

    companion object {
        const val OPEN = "open"
        const val BUTTON = "button"
        private const val ACTION = "com.neyamat.remote_pc_agent.WIDGET"
        private const val TOKEN = "token"
        private val SLOTS = listOf(R.id.own1, R.id.own2, R.id.own3)

        private fun prefs(context: Context) =
            context.getSharedPreferences("widget", Context.MODE_PRIVATE)

        private fun token(context: Context): String =
            prefs(context).getString(TOKEN, null) ?: UUID.randomUUID().toString().also {
                prefs(context).edit().putString(TOKEN, it).apply()
            }

        fun isOurs(context: Context, intent: Intent): Boolean =
            intent.action == ACTION && MessageDigest.isEqual(
                token(context).toByteArray(),
                (intent.getStringExtra(TOKEN) ?: "").toByteArray(),
            )

        fun setButtons(context: Context, ids: List<String>, names: List<String>) {
            val edit = prefs(context).edit()
            for (i in SLOTS.indices) {
                edit.putString("id$i", ids.getOrNull(i))
                edit.putString("name$i", names.getOrNull(i))
            }
            edit.apply()
            refresh(context)
        }

        /** Also after the language changed. */
        fun refresh(context: Context) {
            val manager = AppWidgetManager.getInstance(context) ?: return
            manager.updateAppWidget(
                ComponentName(context, PadWidget::class.java),
                views(context),
            )
        }

        private fun views(context: Context): RemoteViews {
            val views = RemoteViews(context.packageName, R.layout.pad_widget)
            views.setTextViewText(R.id.talk, Words.of(context).say("Talk", "কথা বলুন"))
            views.setTextViewText(R.id.screen, "Screen")
            views.setOnClickPendingIntent(R.id.talk, tap(context, 20, OPEN, "talk"))
            views.setOnClickPendingIntent(R.id.screen, tap(context, 21, OPEN, "screen"))
            var any = false
            for ((i, slot) in SLOTS.withIndex()) {
                val id = prefs(context).getString("id$i", null)
                val name = prefs(context).getString("name$i", null)
                val there = id != null && name != null
                any = any || there
                views.setViewVisibility(slot, if (there) View.VISIBLE else View.GONE)
                if (there) {
                    views.setTextViewText(slot, name)
                    views.setOnClickPendingIntent(slot, tap(context, 30 + i, BUTTON, id!!))
                }
            }
            views.setViewVisibility(R.id.own_row, if (any) View.VISIBLE else View.GONE)
            return views
        }

        private fun tap(context: Context, code: Int, key: String, value: String): PendingIntent =
            PendingIntent.getActivity(
                context,
                code,
                Intent(context, MainActivity::class.java)
                    .setAction(ACTION)
                    .putExtra(key, value)
                    .putExtra(TOKEN, token(context))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
    }
}
