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
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;

/**
 * Dependency-free smoke test for the JNI bindings. Expected values come from
 * {@code schemsearch-cli --limit 0} on the same files.
 *
 * <p>Usage: {@code java -Djava.library.path=<dir with lib> SchemSearchTest <tests dir>}
 */
public final class SchemSearchTest {
    private static Path tests;
    private static int failures;

    public static void main(String[] args) throws Exception {
        tests = Path.of(args.length > 0 ? args[0] : "tests");
        SchemSearch.loadLibrary();

        run("search finds the CLI matches", SchemSearchTest::searchMatchesCli);
        run("options change results like CLI flags", SchemSearchTest::optionsMatchCli);
        run("fromBytes equals load", SchemSearchTest::fromBytesEqualsLoad);
        run("load errors throw IOException", SchemSearchTest::loadErrors);
        run("closed schematics are rejected", SchemSearchTest::closedSchematic);
        run("invalid threshold is rejected", SchemSearchTest::invalidThreshold);
        run("pattern larger than schematic", SchemSearchTest::patternLargerThanSchematic);
        run("concurrent searches share a pattern", SchemSearchTest::concurrentSearches);

        if (failures > 0) {
            System.out.println(failures + " test(s) failed");
            System.exit(1);
        }
        System.out.println("All tests passed");
    }

    interface Body {
        void run() throws Exception;
    }

    private static void run(String name, Body body) {
        try {
            body.run();
            System.out.println("PASS " + name);
        } catch (Throwable t) {
            failures++;
            System.out.println("FAIL " + name);
            t.printStackTrace(System.out);
        }
    }

    private static Schematic load(String name) throws IOException {
        return Schematic.load(tests.resolve(name));
    }

    private static void check(boolean condition, String message) {
        if (!condition) {
            throw new AssertionError(message);
        }
    }

    private static void checkEquals(Object expected, Object actual) {
        if (!expected.equals(actual)) {
            throw new AssertionError("expected " + expected + " but was " + actual);
        }
    }

    private static void expectThrows(Class<? extends Throwable> type, Body body) {
        try {
            body.run();
        } catch (Throwable t) {
            if (type.isInstance(t)) {
                return;
            }
            throw new AssertionError("expected " + type.getName() + " but got " + t, t);
        }
        throw new AssertionError("expected " + type.getName() + " but nothing was thrown");
    }

    private static void searchMatchesCli() throws IOException {
        try (Schematic simple = load("simple.schem"); Schematic endstone = load("endstone.schem")) {
            List<Match> matches = SchemSearch.search(simple, endstone);
            checkEquals(97715, matches.size());
            checkEquals(new Match(30, 0, 2, 1.0f), matches.get(0));
            checkEquals(new Match(5, 0, 4, 1.0f), matches.get(49));
            checkEquals(new Match(54, 39, 42, 1.0f), matches.get(matches.size() - 1));
        }
    }

    private static void optionsMatchCli() throws IOException {
        try (Schematic random = load("Random.schem"); Schematic pattern = load("Pattern.schem")) {
            checkEquals(List.of(new Match(1, 0, 3, 1.0f)), SchemSearch.search(random, pattern));
            SearchOptions options = SearchOptions.DEFAULT;
            checkEquals(1, SchemSearch.search(random, pattern, options.withIgnoreBlockData(true)).size());
            checkEquals(16, SchemSearch.search(random, pattern, options.withIgnoreAir(true)).size());
            checkEquals(16, SchemSearch.search(random, pattern, options.withAirAsAny(true)).size());
            checkEquals(10, SchemSearch.search(random, pattern, options.withThreshold(0.1f)).size());
        }
    }

    private static void fromBytesEqualsLoad() throws IOException {
        byte[] bytes = Files.readAllBytes(tests.resolve("simple.schem"));
        try (Schematic fromFile = load("simple.schem");
             Schematic fromBytes = Schematic.fromBytes(bytes);
             Schematic endstone = load("endstone.schem")) {
            checkEquals(fromFile.width(), fromBytes.width());
            checkEquals(fromFile.height(), fromBytes.height());
            checkEquals(fromFile.length(), fromBytes.length());
            check(fromFile.width() > 0 && fromFile.height() > 0 && fromFile.length() > 0, "empty dimensions");
            checkEquals(SchemSearch.search(fromFile, endstone), SchemSearch.search(fromBytes, endstone));
        }
    }

    private static void loadErrors() {
        expectThrows(IOException.class, () -> load("does-not-exist.schem"));
        expectThrows(IOException.class, () -> Schematic.fromBytes(new byte[] {1, 2, 3}));
        expectThrows(IOException.class, () -> Schematic.fromBytes(new byte[0]));
        expectThrows(NullPointerException.class, () -> Schematic.fromBytes(null));
    }

    private static void closedSchematic() throws Exception {
        Schematic simple = load("simple.schem");
        Schematic endstone = load("endstone.schem");
        simple.close();
        simple.close();
        expectThrows(IllegalStateException.class, () -> SchemSearch.search(simple, endstone));
        expectThrows(IllegalStateException.class, () -> SchemSearch.search(endstone, simple));
        // A leaked read lock would block close() forever, so close on another thread.
        ExecutorService pool = Executors.newSingleThreadExecutor();
        try {
            pool.submit(endstone::close).get(10, TimeUnit.SECONDS);
        } finally {
            pool.shutdownNow();
        }
    }

    private static void invalidThreshold() {
        expectThrows(IllegalArgumentException.class, () -> SearchOptions.DEFAULT.withThreshold(1.5f));
        expectThrows(IllegalArgumentException.class, () -> SearchOptions.DEFAULT.withThreshold(-0.1f));
        expectThrows(IllegalArgumentException.class, () -> SearchOptions.DEFAULT.withThreshold(Float.NaN));
    }

    private static void patternLargerThanSchematic() throws IOException {
        try (Schematic simple = load("simple.schem"); Schematic endstone = load("endstone.schem")) {
            checkEquals(List.of(), SchemSearch.search(endstone, simple));
        }
    }

    private static void concurrentSearches() throws Exception {
        try (Schematic pattern = load("endstone.schem")) {
            List<Match> expected;
            try (Schematic simple = load("simple.schem")) {
                expected = SchemSearch.search(simple, pattern);
            }
            ExecutorService pool = Executors.newFixedThreadPool(8);
            try {
                List<Future<List<Match>>> futures = new ArrayList<>();
                for (int i = 0; i < 32; i++) {
                    futures.add(pool.submit(() -> {
                        try (Schematic simple = load("simple.schem")) {
                            return SchemSearch.search(simple, pattern);
                        }
                    }));
                }
                for (Future<List<Match>> future : futures) {
                    checkEquals(expected, future.get());
                }
            } finally {
                pool.shutdown();
            }
        }
    }
}
