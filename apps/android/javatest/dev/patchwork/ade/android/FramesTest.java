package dev.patchwork.ade.android;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.List;

final class FramesTest {
    private static int failures;

    public static void main(String[] args) throws Exception {
        Path fixtures = Path.of(args[0]);
        byte[] golden = Files.readAllBytes(fixtures.resolve("frame-v1.bin"));
        String dump = new String(Files.readAllBytes(fixtures.resolve("frame-v1.txt")), StandardCharsets.UTF_8);

        check("the golden frame reads as Rust wrote it", dump.equals(dump(Frames.decode(golden))));

        byte[] versioned = golden.clone();
        versioned[4] = 2;
        rejects("a newer version is turned down", versioned);
        rejects("a foreign frame is turned down", "NOPE\u0001".getBytes(StandardCharsets.US_ASCII));
        rejects("a short frame is turned down", Arrays.copyOf(golden, golden.length - 1));
        rejects("trailing bytes are turned down", Arrays.copyOf(golden, golden.length + 1));
        byte[] tagged = golden.clone();
        tagged[13] = 99;
        rejects("an unknown operation is turned down", tagged);
        byte[] huge = golden.clone();
        huge[5] = (byte) 0xff;
        huge[12] = (byte) 0x7f;
        rejects("a count past the frame is turned down", huge);

        if (failures > 0) {
            System.err.println(failures + " frame contract checks failed");
            System.exit(1);
        }
        System.out.println("frame contract: ok");
    }

    private static void check(String what, boolean ok) {
        if (!ok) {
            failures++;
            System.err.println("FAILED: " + what);
        }
    }

    private static void rejects(String what, byte[] frame) {
        try {
            Frames.decode(frame);
            check(what, false);
        } catch (Frames.Malformed expected) {
            check(what, true);
        }
    }

    private static String value(Object value) {
        if (value instanceof Boolean) {
            return "bool:" + value;
        }
        if (value instanceof Long) {
            return "int:" + value;
        }
        if (value instanceof Float) {
            return "float:" + value;
        }
        if (value instanceof Integer) {
            return String.format("color:%08x", (Integer) value);
        }
        return "text:" + value;
    }

    private static String dump(List<Frames.Op> ops) {
        StringBuilder out = new StringBuilder();
        for (Frames.Op op : ops) {
            switch (op.tag) {
                case Frames.INSERT:
                    out.append("insert parent=").append(op.parent).append(" index=").append(op.index)
                            .append(" id=").append(op.id).append(" kind=").append(op.kind).append('\n');
                    break;
                case Frames.REMOVE:
                    out.append("remove id=").append(op.id).append('\n');
                    break;
                case Frames.MOVE:
                    out.append("move parent=").append(op.parent).append(" id=").append(op.id)
                            .append(" index=").append(op.index).append('\n');
                    break;
                default:
                    out.append("update id=").append(op.id).append('\n');
                    break;
            }
            for (int i = 0; i < op.props.size(); i += 2) {
                out.append("  set ").append(op.props.get(i)).append('=').append(value(op.props.get(i + 1))).append('\n');
            }
            for (String name : op.gone) {
                out.append("  unset ").append(name).append('\n');
            }
        }
        return out.toString();
    }
}
