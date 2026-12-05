package dev.patchwork.ade.android

import java.nio.BufferUnderflowException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets

/** Reads the frames loom-android's frame.rs writes. Plain Kotlin, so it runs off the device too. */
object Frames {
    const val VERSION = 1
    const val INSERT = 1
    const val REMOVE = 2
    const val MOVE = 3
    const val UPDATE = 4

    /** Why a frame was turned down whole, before any of it applied. */
    class Malformed(why: String) : RuntimeException(why)

    class Op {
        @JvmField var tag = 0
        @JvmField var parent = 0L
        @JvmField var index = 0L
        @JvmField var id = 0L
        @JvmField var kind = 0
        @JvmField var props = ArrayList<Any>()
        @JvmField var gone = ArrayList<String>()
    }

    @JvmStatic
    fun decode(data: ByteArray): List<Op> {
        val buf = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN)
        try {
            if (u8(buf) != 'L'.code || u8(buf) != 'O'.code || u8(buf) != 'O'.code || u8(buf) != 'M'.code) {
                throw Malformed("not a Loom frame")
            }
            val version = u8(buf)
            if (version != VERSION) {
                throw Malformed("frame version $version is not supported")
            }
            val count = count(buf)
            val ops = ArrayList<Op>()
            for (i in 0L until count) {
                ops.add(op(buf))
            }
            if (buf.hasRemaining()) {
                throw Malformed("${buf.remaining()} bytes follow the last operation")
            }
            return ops
        } catch (early: BufferUnderflowException) {
            throw Malformed("the frame ends early")
        }
    }

    private fun op(buf: ByteBuffer): Op {
        val op = Op()
        op.tag = u8(buf)
        when (op.tag) {
            INSERT -> {
                op.parent = buf.getLong()
                op.index = buf.getLong()
                op.id = buf.getLong()
                op.kind = u8(buf)
                props(buf, op.props)
            }
            REMOVE -> {
                op.id = buf.getLong()
            }
            MOVE -> {
                op.parent = buf.getLong()
                op.id = buf.getLong()
                op.index = buf.getLong()
            }
            UPDATE -> {
                op.id = buf.getLong()
                props(buf, op.props)
                val removed = count(buf)
                for (i in 0L until removed) {
                    op.gone.add(str(buf))
                }
            }
            else -> throw Malformed("unknown tag ${op.tag}")
        }
        return op
    }

    private fun u8(buf: ByteBuffer): Int {
        return buf.get().toInt() and 0xff
    }

    private fun count(buf: ByteBuffer): Long {
        val count = buf.getLong()
        if (count < 0 || count > buf.remaining()) {
            throw Malformed("the frame ends early")
        }
        return count
    }

    private fun str(buf: ByteBuffer): String {
        val bytes = ByteArray(count(buf).toInt())
        buf.get(bytes)
        return String(bytes, StandardCharsets.UTF_8)
    }

    private fun value(buf: ByteBuffer): Any {
        val tag = u8(buf)
        return when (tag) {
            0 -> u8(buf) != 0
            1 -> buf.getLong()
            2 -> Float.fromBits(buf.getInt())
            3 -> str(buf)
            4 -> {
                val rgba = buf.getInt()
                (rgba ushr 8) or (rgba shl 24)
            }
            else -> throw Malformed("unknown tag $tag")
        }
    }

    private fun props(buf: ByteBuffer, out: ArrayList<Any>) {
        val count = count(buf)
        for (i in 0L until count) {
            out.add(str(buf))
            out.add(value(buf))
        }
    }
}
