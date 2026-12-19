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
 * @param threshold       minimum share of matching blocks, from 0 to 1; same as the CLI's {@code --threshold}
 */
public record SearchOptions(boolean ignoreBlockData, boolean ignoreAir, boolean airAsAny, float threshold) {

    /** The CLI defaults: all flags off, threshold 0.9. */
    public static final SearchOptions DEFAULT = new SearchOptions(false, false, false, 0.9f);

    public SearchOptions {
        if (!(threshold >= 0.0f && threshold <= 1.0f)) {
            throw new IllegalArgumentException("threshold must be between 0 and 1, got " + threshold);
        }
    }

    public SearchOptions withIgnoreBlockData(boolean ignoreBlockData) {
        return new SearchOptions(ignoreBlockData, ignoreAir, airAsAny, threshold);
    }

    public SearchOptions withIgnoreAir(boolean ignoreAir) {
        return new SearchOptions(ignoreBlockData, ignoreAir, airAsAny, threshold);
    }

    public SearchOptions withAirAsAny(boolean airAsAny) {
        return new SearchOptions(ignoreBlockData, ignoreAir, airAsAny, threshold);
    }

    public SearchOptions withThreshold(float threshold) {
        return new SearchOptions(ignoreBlockData, ignoreAir, airAsAny, threshold);
    }
}
