package io.github.artcraftandroid.procraft.canvas

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import java.io.InputStream

/**
 * The pictures that come with Procreate Pocket: the shapes and grains its brushes name (a brush file
 * names one and doesn't hold it) and the small pictures Pocket shows for them. A build made with them
 * has them in the app's assets (`pocket/images` and `pocket/thumbnails`, under the file names Pocket
 * gives them); one made without them has none, and a brush that names one is drawn with a stand-in.
 * The core gives each picture to the brushes that name it (see `supplied_pictures.rs`), and the
 * source library shows them.
 */
class PocketPictures(private val context: Context) {
    @Volatile
    private var imageIndex: Map<String, String>? = null

    @Volatile
    private var thumbnailIndex: Map<String, String>? = null

    private fun listed(dir: String): List<String> = runCatching { context.assets.list(dir)?.toList() }.getOrNull() ?: emptyList()

    /** The pictures' file names by their lower-case names (capitals don't matter to the brushes' names). */
    private fun images(): Map<String, String> =
        imageIndex ?: listed(ASSET_IMAGES).associateBy { it.lowercase() }.also { imageIndex = it }

    /** The small pictures' file names by the lower-case name of the picture they are of (without its ending). */
    private fun thumbnails(): Map<String, String> {
        thumbnailIndex?.let { return it }
        val found = HashMap<String, String>()
        for (file in listed(ASSET_THUMBNAILS)) {
            val key = thumbnailKey(file)
            val old = found[key]
            // of a picture's two (146 and 292 across) the larger, the one named @2x
            if (old == null || (file.contains("@2x", ignoreCase = true) && !old.contains("@2x", ignoreCase = true))) found[key] = file
        }
        thumbnailIndex = found
        return found
    }

    /** Whether the app holds Pocket's pictures. */
    fun has(): Boolean = images().isNotEmpty()

    /** The pictures, by their file names (the ending too), in the order of the alphabet. */
    fun names(): List<String> = images().values.sortedBy { it.lowercase() }

    private fun open(dir: String, file: String): InputStream? = runCatching { context.assets.open("$dir/$file") }.getOrNull()

    /** The file of the picture called [name] (capitals don't matter), as the app holds it; none if it doesn't. */
    fun bytes(name: String): ByteArray? =
        images()[name.lowercase()]?.let { file -> runCatching { open(ASSET_IMAGES, file)?.use { it.readBytes() } }.getOrNull() }

    /** The small picture shown for [name]: Pocket's own if it has one, else the picture itself made small. */
    fun thumbnail(name: String): Bitmap? {
        val own = thumbnails()[baseOf(name).lowercase()]
        if (own != null) return decode(ASSET_THUMBNAILS, own, THUMBNAIL_SIDE)
        return images()[name.lowercase()]?.let { decode(ASSET_IMAGES, it, THUMBNAIL_SIDE) }
    }

    /** The picture [name] at the size the source editor takes: 1024 across where it has that many to give. */
    fun picture(name: String): Bitmap? = images()[name.lowercase()]?.let { decode(ASSET_IMAGES, it, SOURCE_SIDE) }

    private fun decode(dir: String, file: String, side: Int): Bitmap? = runCatching {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        open(dir, file)?.use { BitmapFactory.decodeStream(it, null, bounds) }
        // as many halvings as leave the picture at least [side] across
        var sample = 1
        while (minOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= side) sample *= 2
        val options = BitmapFactory.Options().apply {
            inSampleSize = sample
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        open(dir, file)?.use { BitmapFactory.decodeStream(it, null, options) }
    }.getOrNull()

    /**
     * What Pocket's own brushes use each picture as: bit 1 a shape, bit 2 a grain (`pocket_roles.txt` in the
     * assets, made from the brushes' own files); none for a picture no brush names.
     */
    private val roles: Map<String, Int> by lazy {
        runCatching {
            context.assets.open("pocket_roles.txt").bufferedReader().useLines { lines ->
                val found = HashMap<String, Int>()
                for (line in lines) {
                    val at = line.indexOf('\t')
                    if (at <= 0) continue
                    val flags = line.substring(at)
                    found[line.substring(0, at).lowercase()] = (if ('S' in flags) 1 else 0) or (if ('G' in flags) 2 else 0)
                }
                found
            }
        }.getOrDefault(emptyMap())
    }

    /** Whether [name] can serve as a shape ([grain] false) or as a grain: by what Pocket's brushes use it as; a picture no brush names serves as either. */
    fun serves(name: String, grain: Boolean): Boolean {
        val role = roles[name.lowercase()] ?: 0
        return role == 0 || (role and (if (grain) 2 else 1)) != 0
    }

    /** A file name without its ending. */
    private fun baseOf(fileName: String): String = fileName.substringBeforeLast('.', fileName)

    /**
     * The picture a small picture is of, as the picture's name without its ending: the small one's own
     * name without the ending, the @2x and the word Thumbnail, wherever Pocket put it
     * (`Brush-Artery-Thumbnail-Bark.png`, `Raw-Canvas-Thumbnail.jpg`, `Wax-Crayon-Paper.Thumbnail.png`).
     */
    private fun thumbnailKey(fileName: String): String =
        THUMBNAIL_WORD.replace(DENSITY_ENDING.replace(baseOf(fileName), ""), "").lowercase()

    private companion object {
        const val ASSET_IMAGES = "pocket/images"
        const val ASSET_THUMBNAILS = "pocket/thumbnails"

        /** The small pictures are shown at about this many pixels across. */
        const val THUMBNAIL_SIDE = 256

        /** The editor takes a source 1024 across. */
        const val SOURCE_SIDE = 1024

        val DENSITY_ENDING = Regex("@[23]x\$", RegexOption.IGNORE_CASE)
        val THUMBNAIL_WORD = Regex("[-.]thumbnail(?=[-.]|\$)", RegexOption.IGNORE_CASE)
    }
}
