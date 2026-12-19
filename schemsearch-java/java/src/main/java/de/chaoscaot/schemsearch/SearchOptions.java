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

/**
 * Settings for {@link SchemSearch#search(Schematic, Schematic, SearchOptions)}.
 *
 * @param ignoreBlockData compare block types only, ignoring states such as {@code [facing=north]};
 *                        same as the CLI's {@code --ignore-data}
 * @param ignoreAir       same as the CLI's {@code --ignore-air}
 * @param airAsAny        same as the CLI's {@code --air-as-any}
 * @param threshold       share of matching blocks a match must exceed, from 0 (inclusive) to 1 (exclusive);
 *                        same cutoff as the CLI's {@code --threshold}
 * @param limit           maximum number of matches to return, 0 for no limit; same as the CLI's {@code --limit}.
 *                        Like the CLI, the native search still collects every match before applying the limit.
 */
public record SearchOptions(boolean ignoreBlockData, boolean ignoreAir, boolean airAsAny, float threshold,
                            int limit) {

    /** The CLI defaults: all flags off, threshold 0.9, at most 50 matches. */
    public static final SearchOptions DEFAULT = new SearchOptions(false, false, false, 0.9f, 50);

    public SearchOptions {
        // The search returns nothing at 1.0, so reject it instead of failing silently.
        if (!(threshold >= 0.0f && threshold < 1.0f)) {
            throw new IllegalArgumentException("threshold must be at least 0 and below 1, got " + threshold);
        }
        if (limit < 0) {
            throw new IllegalArgumentException("limit must not be negative, got " + limit);
        }
    }

    public SearchOptions withIgnoreBlockData(boolean ignoreBlockData) {
        return new SearchOptions(ignoreBlockData, ignoreAir, airAsAny, threshold, limit);
    }

    public SearchOptions withIgnoreAir(boolean ignoreAir) {
        return new SearchOptions(ignoreBlockData, ignoreAir, airAsAny, threshold, limit);
    }

    public SearchOptions withAirAsAny(boolean airAsAny) {
        return new SearchOptions(ignoreBlockData, ignoreAir, airAsAny, threshold, limit);
    }

    public SearchOptions withThreshold(float threshold) {
        return new SearchOptions(ignoreBlockData, ignoreAir, airAsAny, threshold, limit);
    }

    public SearchOptions withLimit(int limit) {
        return new SearchOptions(ignoreBlockData, ignoreAir, airAsAny, threshold, limit);
    }
}
