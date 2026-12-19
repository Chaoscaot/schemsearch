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

import java.lang.ref.Reference;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;

/**
 * Searches Sponge schematics for a pattern through the native {@code schemsearch_java} library.
 *
 * <p>Call {@link #loadLibrary()} or {@link #load(Path)} once before any other method.
 */
public final class SchemSearch {
    private SchemSearch() {
    }

    /** Loads {@code schemsearch_java} from {@code java.library.path}. */
    public static void loadLibrary() {
        System.loadLibrary("schemsearch_java");
    }

    /** Loads the native library from a file, for example {@code libschemsearch_java.so}. */
    public static void load(Path library) {
        Objects.requireNonNull(library, "library");
        System.load(library.toAbsolutePath().toString());
    }

    /** Searches with {@link SearchOptions#DEFAULT}. */
    public static List<Match> search(Schematic schematic, Schematic pattern) {
        return search(schematic, pattern, SearchOptions.DEFAULT);
    }

    /**
     * Finds positions where {@code pattern} occurs in {@code schematic}.
     *
     * @return at most {@code options.limit()} matches (all when the limit is 0), in the order the native search reports them
     * @throws IllegalStateException if either schematic is closed
     */
    public static List<Match> search(Schematic schematic, Schematic pattern, SearchOptions options) {
        Objects.requireNonNull(schematic, "schematic");
        Objects.requireNonNull(pattern, "pattern");
        Objects.requireNonNull(options, "options");
        float[] flat;
        long s = schematic.acquire();
        try {
            long p = pattern.acquire();
            try {
                flat = Native.searchV2(s, p, options.ignoreBlockData(), options.ignoreBlockEntities(),
                        options.ignoreAir(), options.airAsAny(), options.ignoreEntities(),
                        options.threshold(), options.limit());
            } finally {
                pattern.release();
            }
        } finally {
            schematic.release();
            // Defensive: the search count, not reachability, keeps the handles alive.
            Reference.reachabilityFence(schematic);
            Reference.reachabilityFence(pattern);
        }
        List<Match> matches = new ArrayList<>(flat.length / 4);
        for (int i = 0; i < flat.length; i += 4) {
            matches.add(new Match((int) flat[i], (int) flat[i + 1], (int) flat[i + 2], flat[i + 3]));
        }
        return Collections.unmodifiableList(matches);
    }
}
