package com.crayen.domovoi

import android.app.Application
import android.content.Context
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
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
        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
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
        .diskCache { DiskCache.Builder().directory(context.cacheDir.resolve("image_cache")).maxSizeBytes(512L * 1024 * 1024).build() }
        .build()

    companion object {
        fun core(context: Context): Core = (context.applicationContext as DomovoiApp).core
    }
}
