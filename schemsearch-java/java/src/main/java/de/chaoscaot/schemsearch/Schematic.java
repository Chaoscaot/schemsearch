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
import java.nio.file.Path;
import java.util.Objects;
import java.util.concurrent.locks.Lock;
import java.util.concurrent.locks.ReentrantReadWriteLock;

/**
 * A Sponge schematic (v1, v2 or v3) loaded into native memory.
 *
 * <p>Load a pattern once and search many schematics with it. Searches may run
 * on several threads at once. {@link #close()} waits for running searches and
 * then frees the native memory.
 */
public final class Schematic implements AutoCloseable {
    private final ReentrantReadWriteLock lock = new ReentrantReadWriteLock();
    private final int width;
    private final int height;
    private final int length;
    private long handle;

    private Schematic(long handle) {
        this.handle = handle;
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
    }

    /**
     * Loads a gzip-compressed {@code .schem} file.
     *
     * @throws IOException if the file cannot be read or is not a valid schematic
     */
    public static Schematic load(Path path) throws IOException {
        Objects.requireNonNull(path, "path");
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

    /** Takes the read lock and returns the live handle. Release with {@link #release()}. */
    long acquire() {
        Lock read = lock.readLock();
        read.lock();
        if (handle == 0) {
            read.unlock();
            throw new IllegalStateException("Schematic is closed");
        }
        return handle;
    }

    void release() {
        lock.readLock().unlock();
    }

    /** Frees the native memory. Waits for running searches. Later calls do nothing. */
    @Override
    public void close() {
        Lock write = lock.writeLock();
        write.lock();
        try {
            if (handle != 0) {
                Native.free(handle);
                handle = 0;
            }
        } finally {
            write.unlock();
        }
    }
}
