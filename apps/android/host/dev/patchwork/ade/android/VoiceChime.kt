package dev.patchwork.ade.android

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.util.Log
import kotlin.math.PI
import kotlin.math.exp
import kotlin.math.min
import kotlin.math.sin

/**
 * The short bells a live conversation plays: when it starts and ends, when the phone loses the
 * microphone, and when the agent waits for an answer. Each is a few notes synthesized here, the
 * same notes the desktop app plays.
 */
object VoiceChime {
    private const val RATE = 48_000
    private const val PEAK = 0.2
    private const val TAIL = 0.9
    private const val ATTACK = 0.006

    private const val D5 = 587.33
    private const val A5 = 880.0
    private const val A4 = 440.0
    private const val F_SHARP4 = 369.99
    private const val G5 = 783.99
    private const val C6 = 1046.5

    /** Plays the chime named `name`: `start`, `end`, `lost` or `approval`. */
    fun play(name: String?) {
        val notes =
            when (name) {
                "start" -> listOf(Note(D5, 0.0, 0.16), Note(A5, 0.09, 0.22))
                "end" -> listOf(Note(A5, 0.0, 0.16), Note(D5, 0.09, 0.22))
                "lost" -> listOf(Note(A4, 0.0, 0.2), Note(F_SHARP4, 0.15, 0.3))
                "approval" ->
                    listOf(Note(G5, 0.0, 0.1), Note(G5, 0.11, 0.1), Note(C6, 0.22, 0.2))
                else -> return
            }
        Thread({ sound(notes) }, "patchwork-chime").start()
    }

    private fun sound(notes: List<Note>) {
        val samples = render(notes)
        val track =
            try {
                AudioTrack.Builder()
                    .setAudioAttributes(
                        AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
                            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                            .build()
                    )
                    .setAudioFormat(
                        AudioFormat.Builder()
                            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                            .setSampleRate(RATE)
                            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                            .build()
                    )
                    .setTransferMode(AudioTrack.MODE_STATIC)
                    .setBufferSizeInBytes(samples.size * 2)
                    .build()
            } catch (failed: RuntimeException) {
                Log.w("Patchwork", "the chime did not play", failed)
                return
            }
        try {
            track.write(samples, 0, samples.size)
            track.play()
            Thread.sleep((samples.size * 1000L) / RATE + 50)
        } catch (failed: RuntimeException) {
            Log.w("Patchwork", "the chime did not play", failed)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        } finally {
            track.release()
        }
    }

/** One note: its pitch in hertz, when it starts and how fast it fades, both in seconds. */
    private class Note(val pitch: Double, val at: Double, val fade: Double)

    /** Each note a soft bell: the tone, with its octave and twelfth fading faster over it. */
    private fun render(notes: List<Note>): ShortArray {
        val length = notes.maxOf { it.at } + TAIL
        val out = DoubleArray((length * RATE).toInt())
        for (note in notes) {
            val from = (note.at * RATE).toInt()
            for (index in from until out.size) {
                val t = (index - from).toDouble() / RATE
                val swell = min(1.0, t / ATTACK) * exp(-t / note.fade)
                val phase = 2 * PI * note.pitch * t
                val tone =
                    sin(phase) + 0.3 * sin(2 * phase) * exp(-t / (note.fade * 0.5)) +
                        0.1 * sin(3 * phase) * exp(-t / (note.fade * 0.3))
                out[index] += tone * swell / 1.4
            }
        }
        return ShortArray(out.size) { i ->
            ((out[i] * PEAK).coerceIn(-1.0, 1.0) * Short.MAX_VALUE).toInt().toShort()
        }
    }
}
