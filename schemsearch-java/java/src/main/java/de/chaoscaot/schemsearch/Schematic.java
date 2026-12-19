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
import java.nio.file.FileSystems;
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

        /** Closes the schematic. Called once by the cleaner, from close() or after garbage collection. */
        @Override
        public void run() {
            long idle;
            synchronized (this) {
                closed = true;
                idle = takeIfIdle();
            }
            free(idle);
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
        int[] dims;
        try {
            dims = Native.dimensions(handle);
        } catch (RuntimeException | Error e) {
            Native.free(handle);
            throw e;
        }
        this.width = dims[0];
        this.height = dims[1];
        this.length = dims[2];
        this.state = new State(handle);
        this.cleanable = CLEANER.register(this, state);
    }

    /**
     * Loads a gzip-compressed {@code .schem} file. Paths on other file systems, such as inside a
     * ZIP file, are read into memory first.
     *
     * @throws IOException if the file cannot be read or is not a valid schematic
     */
    public static Schematic load(Path path) throws IOException {
        Objects.requireNonNull(path, "path");
        if (path.getFileSystem() != FileSystems.getDefault()) {
            return fromBytes(Files.readAllBytes(path));
        }
        return new Schematic(Native.loadFile(path.toString()));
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
        return state.acquire();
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
        cleanable.clean();
    }
}
