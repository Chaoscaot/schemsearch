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

/** JNI entry points implemented in {@code schemsearch-java/src/lib.rs}. */
final class Native {
    private Native() {
    }

    static native long loadBytes(byte[] bytes) throws IOException;

    /** Returns {@code [width, height, length]}. */
    static native int[] dimensions(long handle);

    static native void free(long handle);

    /** Returns at most {@code limit} matches (0 = all), flattened as {@code [x, y, z, percent, ...]}. */
    static native float[] searchV2(long schematic, long pattern, boolean ignoreBlockData,
                                   boolean ignoreBlockEntities, boolean ignoreAir, boolean airAsAny,
                                   boolean ignoreEntities, float threshold, int limit);
}
