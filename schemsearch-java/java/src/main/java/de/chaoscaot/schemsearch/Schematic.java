/*
 * Copyright (C) 2023  Chaoscaot
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published
 * by the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <https://www.gnu.org/licenses/>.
 */

package de.chaoscaot.schemsearch;

import java.io.IOException;
import java.lang.ref.Cleaner;
import java.lang.ref.Reference;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Objects;

/**
 * A Sponge schematic (v1, v2 or v3) loaded into native memory.
 *
 * <p>Load a pattern once and search many schematics with it. Searches may run
 * on several threads at once. {@link #close()} never blocks: it rejects new
 * searches and frees the native memory once running searches finish. A
 * schematic that is never closed is freed when it is garbage collected.
 */
public final class Schematic implements AutoCloseable {
    private static final Cleaner CLEANER = Cleaner.create();

    private final State state;
    private final Cleaner.Cleanable cleanable;
    private final int width;
    private final int height;
    private final int length;

    /** Owns the native handle. Must not reference the {@link Schematic}, or the cleaner never runs. */
    private static final class State implements Runnable {
        private long handle;
        private int searches;
        private boolean closed;

        State(long handle) {
            this.handle = handle;
        }

        synchronized long acquire() {
            if (closed) {
                throw new IllegalStateException("Schematic is closed");
            }
            searches++;
            return handle;
        }

        void release() {
            long idle;
            synchronized (this) {
                searches--;
                idle = takeIfIdle();
            }
            free(idle);
        }

        /** Closes the schematic. Idempotent; also the cleaner action after garbage collection. */
        @Override
        public void run() {
            long idle;
            synchronized (this) {
                closed = true;
                idle = takeIfIdle();
            }
            free(idle);
        }

        synchronized boolean isFreed() {
            return handle == 0;
        }

        private long takeIfIdle() {
            if (!closed || searches > 0) {
                return 0;
            }
            long h = handle;
            handle = 0;
            return h;
        }

        private static void free(long h) {
            if (h != 0) {
                Native.free(h);
            }
        }
    }

    private Schematic(long handle) {
        try {
            int[] dims = Native.dimensions(handle);
            this.width = dims[0];
            this.height = dims[1];
            this.length = dims[2];
            this.state = new State(handle);
            this.cleanable = CLEANER.register(this, state);
        } catch (RuntimeException | Error e) {
            Native.free(handle);
            throw e;
        }
    }

    /**
     * Loads a gzip-compressed {@code .schem} file from any file system, including paths inside ZIP files.
     *
     * @throws IOException if the file cannot be read or is not a valid schematic
     */
    public static Schematic load(Path path) throws IOException {
        Objects.requireNonNull(path, "path");
        byte[] bytes = Files.readAllBytes(path);
        try {
            return fromBytes(bytes);
        } catch (IOException e) {
            throw new IOException(path + ": " + e.getMessage(), e);
        }
    }

    /**
     * Parses the bytes of a gzip-compressed {@code .schem} file.
     *
     * @throws IOException if the bytes are not a valid schematic
     */
    public static Schematic fromBytes(byte[] bytes) throws IOException {
        Objects.requireNonNull(bytes, "bytes");
        return new Schematic(Native.loadBytes(bytes));
    }

    public int width() {
        return width;
    }

    public int height() {
        return height;
    }

    public int length() {
        return length;
    }

    /** Marks a search as running and returns the live handle. Pair with {@link #release()}. */
    long acquire() {
        try {
            return state.acquire();
        } finally {
            Reference.reachabilityFence(this);
        }
    }

    void release() {
        state.release();
    }

    /**
     * Rejects new searches and frees the native memory once running searches finish.
     * Does not block. Later calls do nothing.
     */
    @Override
    public void close() {
        // Close directly: clean() returns at once if another thread is still running the action.
        state.run();
        cleanable.clean();
    }

    /** For tests: whether the native memory has been freed. */
    boolean isFreed() {
        return state.isFreed();
    }
}
