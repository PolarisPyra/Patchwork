package dev.patchwork.ade.android;

import java.nio.BufferUnderflowException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/** Reads the frames loom-android's frame.rs writes. Plain Java, so it runs off the device too. */
final class Frames {
    static final int VERSION = 1;
    static final int INSERT = 1;
    static final int REMOVE = 2;
    static final int MOVE = 3;
    static final int UPDATE = 4;

    private Frames() {}

    /** Why a frame was turned down whole, before any of it applied. */
    static final class Malformed extends RuntimeException {
        Malformed(String why) {
            super(why);
        }
    }

    static final class Op {
        int tag;
        long parent;
        long index;
        long id;
        int kind;
        ArrayList<Object> props = new ArrayList<>();
        ArrayList<String> gone = new ArrayList<>();
    }

    static List<Op> decode(byte[] data) {
        ByteBuffer buf = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN);
        try {
            if (u8(buf) != 'L' || u8(buf) != 'O' || u8(buf) != 'O' || u8(buf) != 'M') {
                throw new Malformed("not a Loom frame");
            }
            int version = u8(buf);
            if (version != VERSION) {
                throw new Malformed("frame version " + version + " is not supported");
            }
            long count = count(buf);
            ArrayList<Op> ops = new ArrayList<>();
            for (long i = 0; i < count; i++) {
                ops.add(op(buf));
            }
            if (buf.hasRemaining()) {
                throw new Malformed(buf.remaining() + " bytes follow the last operation");
            }
            return ops;
        } catch (BufferUnderflowException early) {
            throw new Malformed("the frame ends early");
        }
    }

    private static Op op(ByteBuffer buf) {
        Op op = new Op();
        op.tag = u8(buf);
        switch (op.tag) {
            case INSERT:
                op.parent = buf.getLong();
                op.index = buf.getLong();
                op.id = buf.getLong();
                op.kind = u8(buf);
                props(buf, op.props);
                break;
            case REMOVE:
                op.id = buf.getLong();
                break;
            case MOVE:
                op.parent = buf.getLong();
                op.id = buf.getLong();
                op.index = buf.getLong();
                break;
            case UPDATE:
                op.id = buf.getLong();
                props(buf, op.props);
                long removed = count(buf);
                for (long i = 0; i < removed; i++) {
                    op.gone.add(str(buf));
                }
                break;
            default:
                throw new Malformed("unknown tag " + op.tag);
        }
        return op;
    }

    private static int u8(ByteBuffer buf) {
        return buf.get() & 0xff;
    }

    private static long count(ByteBuffer buf) {
        long count = buf.getLong();
        if (count < 0 || count > buf.remaining()) {
            throw new Malformed("the frame ends early");
        }
        return count;
    }

    private static String str(ByteBuffer buf) {
        byte[] bytes = new byte[(int) count(buf)];
        buf.get(bytes);
        return new String(bytes, StandardCharsets.UTF_8);
    }

    private static Object value(ByteBuffer buf) {
        int tag = u8(buf);
        switch (tag) {
            case 0:
                return u8(buf) != 0;
            case 1:
                return buf.getLong();
            case 2:
                return Float.intBitsToFloat(buf.getInt());
            case 3:
                return str(buf);
            case 4:
                int rgba = buf.getInt();
                return Integer.valueOf((rgba >>> 8) | (rgba << 24));
            default:
                throw new Malformed("unknown tag " + tag);
        }
    }

    private static void props(ByteBuffer buf, ArrayList<Object> out) {
        long count = count(buf);
        for (long i = 0; i < count; i++) {
            out.add(str(buf));
            out.add(value(buf));
        }
    }
}
