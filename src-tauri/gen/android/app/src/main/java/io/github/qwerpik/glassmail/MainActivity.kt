package io.github.qwerpik.glassmail

import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.drawable.Drawable
import android.os.Build
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override val handleBackNavigation: Boolean = true
  private val systemBarsBackground = SystemBarsDrawable()

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    ViewCompat.setOnApplyWindowInsetsListener(webView) { view, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
      val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime())
      systemBarsBackground.setTopInset(bars.top)
      val layout = view.layoutParams as ViewGroup.MarginLayoutParams
      val bottom = maxOf(bars.bottom, keyboard.bottom)
      if (layout.leftMargin != bars.left || layout.topMargin != bars.top || layout.rightMargin != bars.right || layout.bottomMargin != bottom) {
        layout.setMargins(bars.left, bars.top, bars.right, bottom)
        view.layoutParams = layout
      }
      WindowInsetsCompat.CONSUMED
    }
  }

  fun applySystemBars(topColor: Int, bottomColor: Int, darkIcons: Boolean) {
    systemBarsBackground.setColors(topColor, bottomColor)
    if (window.decorView.background !== systemBarsBackground) {
      window.setBackgroundDrawable(systemBarsBackground)
    }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      window.isStatusBarContrastEnforced = false
      window.isNavigationBarContrastEnforced = false
    }
    @Suppress("DEPRECATION")
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) {
      window.statusBarColor = topColor
      window.navigationBarColor = bottomColor
    }
    WindowCompat.getInsetsController(window, window.decorView).apply {
      isAppearanceLightStatusBars = darkIcons
      isAppearanceLightNavigationBars = darkIcons
    }
  }

  private class SystemBarsDrawable : Drawable() {
    private val topPaint = Paint()
    private val bottomPaint = Paint()
    private var topInset = 0
    private var configured = false

    fun setColors(topColor: Int, bottomColor: Int) {
      topPaint.color = topColor
      bottomPaint.color = bottomColor
      configured = true
      invalidateSelf()
    }

    fun setTopInset(inset: Int) {
      if (topInset != inset) {
        topInset = inset
        if (configured) {
          invalidateSelf()
        }
      }
    }

    override fun draw(canvas: Canvas) {
      if (!configured) return
      val b = bounds
      val split = if (topInset > 0) (b.top + topInset).coerceAtMost(b.bottom) else b.top + b.height() / 2
      canvas.drawRect(b.left.toFloat(), b.top.toFloat(), b.right.toFloat(), split.toFloat(), topPaint)
      canvas.drawRect(b.left.toFloat(), split.toFloat(), b.right.toFloat(), b.bottom.toFloat(), bottomPaint)
    }

    override fun setAlpha(alpha: Int) {
      topPaint.alpha = alpha
      bottomPaint.alpha = alpha
    }

    override fun setColorFilter(colorFilter: ColorFilter?) {
      topPaint.colorFilter = colorFilter
      bottomPaint.colorFilter = colorFilter
    }

    @Deprecated("Deprecated in Java")
    override fun getOpacity(): Int = PixelFormat.OPAQUE
  }
}
