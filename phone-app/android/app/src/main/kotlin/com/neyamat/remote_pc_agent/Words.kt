package com.neyamat.remote_pc_agent

import android.content.Context

/**
 * The language of the texts outside the Flutter screens: the floating
 * button, notifications and the widget. The app tells which one; until
 * it has, the phone's own language counts.
 */
class Words private constructor(private val bangla: Boolean) {

    fun say(english: String, bangla: String) = if (this.bangla) bangla else english

    companion object {
        private const val KEY = "bangla"

        private fun prefs(context: Context) =
            context.getSharedPreferences("overlay_bubble", Context.MODE_PRIVATE)

        fun of(context: Context): Words {
            val phone = context.resources.configuration.locales[0].language == "bn"
            return Words(prefs(context).getBoolean(KEY, phone))
        }

        fun set(context: Context, bangla: Boolean) =
            prefs(context).edit().putBoolean(KEY, bangla).apply()
    }
}
