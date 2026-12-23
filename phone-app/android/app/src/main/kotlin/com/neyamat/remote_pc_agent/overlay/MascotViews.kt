package com.neyamat.remote_pc_agent.overlay

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import android.graphics.RadialGradient
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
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
 * What the mascot shows. The same states, words and colours as the
 * notch on the PC (ui/notch.slint).
 */
enum class Mood(val color: Int) {
    OFFLINE(Color.rgb(107, 114, 128)),
    IDLE(Color.rgb(70, 76, 90)),
    LISTENING(Color.rgb(45, 212, 191)),
    THINKING(Color.rgb(167, 139, 250)),
    WORKING(Color.rgb(56, 189, 248)),
    PAUSED(Color.rgb(251, 191, 36)),
    CONFIRM(Color.rgb(251, 191, 36));

    /** Something is going on: the ring breathes. */
    val busy: Boolean get() = this == THINKING || this == WORKING || this == CONFIRM
}

object Ink {
    val field = Color.rgb(23, 25, 31)
    val fieldPressed = Color.rgb(44, 48, 58)
    val line = Color.rgb(44, 48, 58)
    val dim = Color.rgb(173, 180, 194)
    val stopText = Color.rgb(252, 165, 165)
}

/**
 * The floating mascot: a black disc with the mascot in it, a ring in
 * the state's colour and a small mark, so a state is never told by
 * colour alone.
 */
class MascotBubble(context: Context) : View(context) {
    private val density = resources.displayMetrics.density
    private val art = BitmapFactory.decodeResource(resources, R.drawable.mascot)
    private val source = Rect(0, 0, art.width, art.height)
    private val picture = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val glow = Paint(Paint.ANTI_ALIAS_FLAG)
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
            picture.colorFilter = if (value == Mood.OFFLINE) {
                ColorMatrixColorFilter(ColorMatrix().apply { setSaturation(0.15f) })
            } else {
                null
            }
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
        fill.color = Color.BLACK
        canvas.drawCircle(cx, cy, radius, fill)

        if (mood != Mood.IDLE && mood != Mood.OFFLINE) {
            val reach = radius * (0.95f + 0.25f * min(1f, level))
            glow.shader = RadialGradient(
                cx, cy, reach,
                intArrayOf(withAlpha(mood.color, 0.5f * beat), withAlpha(mood.color, 0.12f * beat), 0),
                floatArrayOf(0f, 0.7f, 1f),
                Shader.TileMode.CLAMP,
            )
            canvas.drawCircle(cx, cy, radius, glow)
        }

        val w = width * 0.80f
        val h = w * art.height / art.width
        canvas.drawBitmap(art, source, RectF(cx - w / 2, cy - h / 2, cx + w / 2, cy + h / 2), picture)

        val quiet = mood == Mood.IDLE || mood == Mood.OFFLINE
        ring.strokeWidth = d(if (quiet) 1f else 2.5f)
        ring.color = withAlpha(mood.color, if (quiet) 1f else beat)
        canvas.drawCircle(cx, cy, radius - ring.strokeWidth / 2, ring)
        if (mood != Mood.IDLE) drawMark(canvas, cx + radius * 0.68f, cy + radius * 0.68f)
    }

    private fun drawMark(canvas: Canvas, x: Float, y: Float) {
        val r = d(9f)
        fill.color = Color.BLACK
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
                Kind.STOP -> Ink.stopText
                Kind.TEXT -> Ink.dim
            },
        )
        fun shape(color: Int) = GradientDrawable().apply {
            cornerRadius = 12 * density
            setColor(color)
            if (kind == Kind.QUIET) setStroke(density.toInt().coerceAtLeast(1), Ink.line)
            if (kind == Kind.STOP) setStroke(density.toInt().coerceAtLeast(1), Color.argb(176, 220, 38, 38))
        }
        val (rest, pressed) = when (kind) {
            Kind.MAIN -> Color.rgb(109, 77, 242) to Color.rgb(91, 62, 214)
            Kind.QUIET -> Ink.field to Ink.fieldPressed
            Kind.STOP -> Color.argb(38, 220, 38, 38) to Color.argb(102, 220, 38, 38)
            Kind.TEXT -> Color.TRANSPARENT to Ink.fieldPressed
        }
        background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), shape(pressed))
            addState(intArrayOf(), shape(rest))
        }
    }

    // Read aloud as a button.
    override fun getAccessibilityClassName(): CharSequence = "android.widget.Button"
}
