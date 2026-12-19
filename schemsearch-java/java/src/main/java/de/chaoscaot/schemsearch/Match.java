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
 * A place where the pattern matched.
 *
 * @param x       X offset of the pattern's origin in the searched schematic
 * @param y       Y offset of the pattern's origin in the searched schematic
 * @param z       Z offset of the pattern's origin in the searched schematic
 * @param percent share of matching pattern blocks, from 0 to 1
 */
public record Match(int x, int y, int z, float percent) {
}
