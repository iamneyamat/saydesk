package com.neyamat.remote_pc_agent.overlay

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.view.Gravity
import android.view.View
import android.view.animation.LinearInterpolator
import android.widget.TextView
import com.neyamat.remote_pc_agent.R
import kotlin.math.PI
import kotlin.math.min
import kotlin.math.sin

/**
 * What the floating button shows. The same states and colours as the
 * notch on the PC (ui/notch.slint).
 */
enum class Mood(val color: Int) {
    OFFLINE(Color.rgb(141, 148, 153)),
    IDLE(Color.rgb(52, 57, 62)),
    LISTENING(Color.rgb(134, 211, 207)),
    THINKING(Color.WHITE),
    WORKING(Color.WHITE),
    PAUSED(Color.rgb(240, 198, 116)),
    CONFIRM(Color.rgb(240, 198, 116));

    /** Something is going on: the ring breathes. */
    val busy: Boolean get() = this == THINKING || this == WORKING || this == CONFIRM
}

object Shade {
    val ground = Color.rgb(19, 20, 21)
    val field = Color.rgb(26, 28, 31)
    val fieldPressed = Color.rgb(38, 41, 45)
    val line = Color.rgb(52, 57, 62)
    val dim = Color.rgb(173, 179, 184)
    val accent = Color.rgb(15, 124, 121)
    val accentPressed = Color.rgb(11, 105, 103)
    val danger = Color.rgb(201, 58, 52)
    val stopText = Color.rgb(245, 163, 160)
}

/**
 * The floating button: a dark disc with the SayDesk mark, a ring in the
 * state's colour and a small sign, so a state is never told by colour
 * alone. While it listens the ring grows with the voice.
 */
class FloatingButton(context: Context) : View(context) {
    private val density = resources.displayMetrics.density
    private val mark = context.getDrawable(R.drawable.ic_stat_saydesk)!!.mutate()
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val letter = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textAlign = Paint.Align.CENTER
        typeface = Typeface.DEFAULT_BOLD
    }
    private var beat = 1f
    private var breath: ValueAnimator? = null

    var mood: Mood = Mood.IDLE
        set(value) {
            if (field == value) return
            field = value
            mark.setTint(if (value == Mood.OFFLINE) value.color else Color.WHITE)
            breathe()
            invalidate()
        }

    /** Microphone level, 0 to 1. Safe from the audio thread. */
    @Volatile
    var level: Float = 0f
        set(value) {
            field = value
            if (mood == Mood.LISTENING) postInvalidateOnAnimation()
        }

    // The animator follows Android's own "remove animations" setting.
    private fun breathe() {
        breath?.cancel()
        breath = null
        beat = 1f
        if (!mood.busy || !isAttachedToWindow) return
        breath = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 1600
            repeatCount = ValueAnimator.INFINITE
            interpolator = LinearInterpolator()
            addUpdateListener {
                beat = 0.7f + 0.3f * sin(it.animatedFraction * 2 * PI).toFloat()
                invalidate()
            }
            start()
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        breathe()
    }

    override fun onDetachedFromWindow() {
        breath?.cancel()
        breath = null
        super.onDetachedFromWindow()
    }

    private fun d(value: Float) = value * density

    override fun onDraw(canvas: Canvas) {
        val cx = width / 2f
        val cy = height / 2f
        val radius = min(cx, cy) - d(2f)
        fill.color = Shade.ground
        canvas.drawCircle(cx, cy, radius, fill)

        val half = (radius * 0.52f).toInt()
        mark.setBounds(cx.toInt() - half, cy.toInt() - half, cx.toInt() + half, cy.toInt() + half)
        mark.draw(canvas)

        val quiet = mood == Mood.IDLE || mood == Mood.OFFLINE
        val loud = if (mood == Mood.LISTENING) 4f * min(1f, level) else 0f
        ring.strokeWidth = d(if (quiet) 1f else 2.5f + loud)
        ring.color = withAlpha(mood.color, if (quiet) 1f else beat)
        canvas.drawCircle(cx, cy, radius - ring.strokeWidth / 2, ring)
        if (mood != Mood.IDLE) drawMark(canvas, cx + radius * 0.68f, cy + radius * 0.68f)
    }

    private fun drawMark(canvas: Canvas, x: Float, y: Float) {
        val r = d(9f)
        fill.color = Shade.ground
        canvas.drawCircle(x, y, r, fill)
        ring.strokeWidth = d(1.8f)
        ring.color = mood.color
        canvas.drawCircle(x, y, r - d(0.9f), ring)
        fill.color = mood.color
        when (mood) {
            Mood.PAUSED -> {
                canvas.drawRect(x - d(3f), y - d(3.5f), x - d(1f), y + d(3.5f), fill)
                canvas.drawRect(x + d(1f), y - d(3.5f), x + d(3f), y + d(3.5f), fill)
            }
            Mood.CONFIRM, Mood.OFFLINE -> {
                letter.color = mood.color
                letter.textSize = d(12f)
                canvas.drawText(if (mood == Mood.CONFIRM) "?" else "!", x, y + d(4.2f), letter)
            }
            Mood.LISTENING -> for ((i, tall) in listOf(3f, 5f, 3f).withIndex()) {
                val bx = x + d((i - 1) * 3.4f)
                canvas.drawRoundRect(bx - d(0.9f), y - d(tall), bx + d(0.9f), y + d(tall), d(1f), d(1f), fill)
            }
            Mood.THINKING -> for (i in -1..1) canvas.drawCircle(x + d(i * 3.4f), y, d(1.3f), fill)
            Mood.WORKING -> canvas.drawCircle(x, y, d(3.6f), fill)
            Mood.IDLE -> Unit
        }
    }

    private fun withAlpha(color: Int, alpha: Float) =
        Color.argb((255 * alpha).toInt().coerceIn(0, 255), Color.red(color), Color.green(color), Color.blue(color))
}

/** A flat button like the ones in the PC notch. */
class PanelButton(context: Context, private val kind: Kind) : TextView(context) {
    enum class Kind { MAIN, QUIET, STOP, TEXT }

    init {
        val density = resources.displayMetrics.density
        textSize = if (kind == Kind.TEXT) 13f else 14f
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        gravity = Gravity.CENTER
        isClickable = true
        isFocusable = true
        minHeight = (44 * density).toInt()
        val side = ((if (kind == Kind.TEXT) 4 else 14) * density).toInt()
        setPadding(side, 0, side, 0)
        setTextColor(
            when (kind) {
                Kind.MAIN, Kind.QUIET -> Color.WHITE
                Kind.STOP -> Shade.stopText
                Kind.TEXT -> Shade.dim
            },
        )
        fun shape(color: Int) = GradientDrawable().apply {
            cornerRadius = 12 * density
            setColor(color)
            if (kind == Kind.QUIET) setStroke(density.toInt().coerceAtLeast(1), Shade.line)
            if (kind == Kind.STOP) setStroke(density.toInt().coerceAtLeast(1), Shade.danger)
        }
        val (rest, pressed) = when (kind) {
            Kind.MAIN -> Shade.accent to Shade.accentPressed
            Kind.QUIET -> Shade.field to Shade.fieldPressed
            Kind.STOP -> Shade.field to Color.rgb(70, 30, 29)
            Kind.TEXT -> Color.TRANSPARENT to Shade.fieldPressed
        }
        background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), shape(pressed))
            addState(intArrayOf(), shape(rest))
        }
    }

    // Read aloud as a button.
    override fun getAccessibilityClassName(): CharSequence = "android.widget.Button"
}
