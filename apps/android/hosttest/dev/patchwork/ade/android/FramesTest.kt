package dev.patchwork.ade.android

import java.nio.charset.StandardCharsets
import java.nio.file.Files
import java.nio.file.Path

object FramesTest {
    private var failures = 0

    @JvmStatic
    fun main(args: Array<String>) {
        val fixtures = Path.of(args[0])
        val golden = Files.readAllBytes(fixtures.resolve("frame-v1.bin"))
        val dump = String(Files.readAllBytes(fixtures.resolve("frame-v1.txt")), StandardCharsets.UTF_8)

        check("the golden frame reads as Rust wrote it", dump == dump(Frames.decode(golden)))

        val versioned = golden.clone()
        versioned[4] = 2
        rejects("a newer version is turned down", versioned)
        rejects("a foreign frame is turned down", "NOPE\u0001".toByteArray(StandardCharsets.US_ASCII))
        rejects("a short frame is turned down", golden.copyOf(golden.size - 1))
        rejects("trailing bytes are turned down", golden.copyOf(golden.size + 1))
        val tagged = golden.clone()
        tagged[13] = 99
        rejects("an unknown operation is turned down", tagged)
        val huge = golden.clone()
        huge[5] = 0xff.toByte()
        huge[12] = 0x7f
        rejects("a count past the frame is turned down", huge)

        if (failures > 0) {
            System.err.println("$failures frame contract checks failed")
            System.exit(1)
        }
        println("frame contract: ok")
    }

    private fun check(what: String, ok: Boolean) {
        if (!ok) {
            failures++
            System.err.println("FAILED: $what")
        }
    }

    private fun rejects(what: String, frame: ByteArray) {
        try {
            Frames.decode(frame)
            check(what, false)
        } catch (expected: Frames.Malformed) {
            check(what, true)
        }
    }

    private fun value(value: Any?): String {
        if (value is Boolean) {
            return "bool:$value"
        }
        if (value is Long) {
            return "int:$value"
        }
        if (value is Float) {
            return "float:$value"
        }
        if (value is Int) {
            return String.format("color:%08x", value)
        }
        return "text:$value"
    }

    private fun dump(ops: List<Frames.Op>): String {
        val out = StringBuilder()
        for (op in ops) {
            when (op.tag) {
                Frames.INSERT ->
                    out.append("insert parent=").append(op.parent).append(" index=").append(op.index)
                        .append(" id=").append(op.id).append(" kind=").append(op.kind).append('\n')
                Frames.REMOVE -> out.append("remove id=").append(op.id).append('\n')
                Frames.MOVE ->
                    out.append("move parent=").append(op.parent).append(" id=").append(op.id)
                        .append(" index=").append(op.index).append('\n')
                else -> out.append("update id=").append(op.id).append('\n')
            }
            for (i in 0 until op.props.size step 2) {
                out.append("  set ").append(op.props[i]).append('=').append(value(op.props[i + 1])).append('\n')
            }
            for (name in op.gone) {
                out.append("  unset ").append(name).append('\n')
            }
        }
        return out.toString()
    }
}
