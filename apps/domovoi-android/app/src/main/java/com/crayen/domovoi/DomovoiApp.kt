package com.crayen.domovoi

import android.app.Application
import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.svg.SvgDecoder
import coil3.disk.DiskCache
import coil3.disk.directory
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.system.SystemSurfaces

/**
 * Owns the one `Core` of the process and tells it when the app comes and goes.
 * Also Coil's image loader: a disk cache big enough for full-size images, read
 * by an image's hash before the network (its URL may have expired).
 */
class DomovoiApp : Application(), SingletonImageLoader.Factory {
    val core: Core by lazy { Core(this) }
    private val surfaces by lazy { SystemSurfaces(this, core) }

    override fun onCreate() {
        super.onCreate()
        core.launch()
        surfaces.start()
        val lifecycle = ProcessLifecycleOwner.get().lifecycle
        // No screen after a moment: the process was started for a push or a button
        // on a notification, and nothing below will ever say it is in the background.
        Handler(Looper.getMainLooper()).postDelayed({
            if (!lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) core.startedWithoutScreen()
        }, NO_SCREEN_MS)
        lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) = core.enterForeground()
            override fun onResume(owner: LifecycleOwner) = core.setFocused(true)
            override fun onPause(owner: LifecycleOwner) = core.setFocused(false)
            override fun onStop(owner: LifecycleOwner) {
                core.enterBackground()
                surfaces.refreshShortcuts()
            }
        })
    }

    override fun newImageLoader(context: PlatformContext): ImageLoader = ImageLoader.Builder(context)
        .components { add(SvgDecoder.Factory()) }
        .diskCache { DiskCache.Builder().directory(context.cacheDir.resolve("image_cache")).maxSizeBytes(512L * 1024 * 1024).build() }
        .build()

    companion object {
        /** How long a process may take to show its first screen before it counts as started without one. */
        private const val NO_SCREEN_MS = 3_000L

        fun core(context: Context): Core = (context.applicationContext as DomovoiApp).core
    }
}
