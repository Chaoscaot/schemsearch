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

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.URI;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.FileSystem;
import java.nio.file.FileSystems;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.zip.GZIPInputStream;
import java.util.zip.GZIPOutputStream;

/**
 * Dependency-free smoke test for the JNI bindings. Expected values come from
 * {@code schemsearch-cli --limit 0} on the same files.
 *
 * <p>Usage: {@code java -Djava.library.path=<dir with lib> SchemSearchTest <tests dir>}
 */
public final class SchemSearchTest {
    private static final SearchOptions ALL = SearchOptions.DEFAULT.withLimit(0);

    private static Path tests;
    private static int failures;

    public static void main(String[] args) throws Exception {
        tests = Path.of(args.length > 0 ? args[0] : "tests");
        SchemSearch.loadLibrary();

        run("search finds the CLI matches", SchemSearchTest::searchMatchesCli);
        run("limit truncates like the CLI", SchemSearchTest::limit);
        run("each option changes results like its CLI flag", SchemSearchTest::optionsMatchCli);
        run("fromBytes equals load", SchemSearchTest::fromBytesEqualsLoad);
        run("load reads paths inside a ZIP file", SchemSearchTest::loadFromZip);
        run("load errors throw IOException", SchemSearchTest::loadErrors);
        run("corrupt block data throws IOException naming the file", SchemSearchTest::corruptBlockData);
        run("closed schematics are rejected", SchemSearchTest::closedSchematic);
        run("invalid options are rejected", SchemSearchTest::invalidOptions);
        run("pattern larger than schematic", SchemSearchTest::patternLargerThanSchematic);
        run("schematic searched for itself", SchemSearchTest::sameSchematicTwice);
        run("concurrent searches share a pattern", SchemSearchTest::concurrentSearches);
        run("close during a search lets it finish", SchemSearchTest::closeDuringSearch);
        run("swapped searches racing close() do not deadlock", SchemSearchTest::swappedSearchesWithClose);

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
            List<Match> matches = SchemSearch.search(simple, endstone, ALL);
            checkEquals(97715, matches.size());
            checkEquals(new Match(30, 0, 2, 1.0f), matches.get(0));
            checkEquals(new Match(5, 0, 4, 1.0f), matches.get(49));
            checkEquals(new Match(54, 39, 42, 1.0f), matches.get(matches.size() - 1));
        }
    }

    private static void limit() throws IOException {
        try (Schematic simple = load("simple.schem"); Schematic endstone = load("endstone.schem")) {
            List<Match> all = SchemSearch.search(simple, endstone, ALL);
            checkEquals(all.subList(0, 50), SchemSearch.search(simple, endstone));
            checkEquals(all.subList(0, 3), SchemSearch.search(simple, endstone, ALL.withLimit(3)));
        }
    }

    /** Each flag gets a case where it alone changes the result, so dropped or swapped flags fail. */
    private static void optionsMatchCli() throws IOException {
        try (Schematic random = load("Random.schem"); Schematic pattern = load("Pattern.schem")) {
            checkEquals(List.of(new Match(1, 0, 3, 1.0f)), SchemSearch.search(random, pattern));
            checkEquals(10, SchemSearch.search(random, pattern, ALL.withThreshold(0.1f)).size());
        }
        try (Schematic dearGod = load("wargears/Dear-God.schem"); Schematic castle = load("gray_castle_complex.schem")) {
            SearchOptions low = ALL.withThreshold(0.2f);
            checkEquals(3115, SchemSearch.search(dearGod, castle, low).size());
            checkEquals(3200, SchemSearch.search(dearGod, castle, low.withIgnoreBlockData(true)).size());
        }
        try (Schematic castle = load("gray_castle_complex.schem"); Schematic endstone = load("endstone.schem")) {
            checkEquals(0, SchemSearch.search(castle, endstone, ALL).size());
            checkEquals(234, SchemSearch.search(castle, endstone, ALL.withIgnoreAir(true)).size());
            checkEquals(660, SchemSearch.search(castle, endstone, ALL.withAirAsAny(true)).size());
        }
        // ignoreBlockEntities: GreyFly has 2 signs missing GlowingText:0 (1073/1078 vs 1075/1078).
        try (Schematic greyfly = load("warships/GreyFly-by-Bosslar.schem");
             Schematic castle = load("gray_castle_complex.schem")) {
            SearchOptions tight = ALL.withThreshold(0.996f);
            checkEquals(0, SchemSearch.search(greyfly, castle, tight).size());
            checkEquals(1, SchemSearch.search(greyfly, castle, tight.withIgnoreBlockEntities(true)).size());
        }
        // ignoreEntities: synthetic 1x1x1 schematics differing only by an entity.
        try (Schematic withEntity = Schematic.fromBytes(minimalV2WithEntity(true));
             Schematic withoutEntity = Schematic.fromBytes(minimalV2WithEntity(false))) {
            checkEquals(0, SchemSearch.search(withoutEntity, withEntity, ALL).size());
            checkEquals(1, SchemSearch.search(withoutEntity, withEntity, ALL.withIgnoreEntities(true)).size());
            checkEquals(1, SchemSearch.search(withEntity, withEntity, ALL).size());
        }
        // 5-argument backwards-compatible constructor keeps CLI defaults.
        checkEquals(SearchOptions.DEFAULT, new SearchOptions(false, false, false, 0.9f, 50));
    }

    private static byte[] minimalV2WithEntity(boolean includeEntity) throws IOException {
        ByteArrayOutputStream nbt = new ByteArrayOutputStream();
        java.io.DataOutputStream out = new java.io.DataOutputStream(nbt);
        out.writeByte(10); // TAG_Compound root
        out.writeUTF("");
        out.writeByte(3); out.writeUTF("Version"); out.writeInt(2);
        out.writeByte(3); out.writeUTF("DataVersion"); out.writeInt(2586);
        out.writeByte(2); out.writeUTF("Width"); out.writeShort(1);
        out.writeByte(2); out.writeUTF("Height"); out.writeShort(1);
        out.writeByte(2); out.writeUTF("Length"); out.writeShort(1);
        out.writeByte(11); out.writeUTF("Offset"); out.writeInt(3); out.writeInt(0); out.writeInt(0); out.writeInt(0);
        out.writeByte(3); out.writeUTF("PaletteMax"); out.writeInt(1);
        out.writeByte(10); out.writeUTF("Palette");
        out.writeByte(3); out.writeUTF("minecraft:stone"); out.writeInt(0);
        out.writeByte(0); // end Palette
        out.writeByte(7); out.writeUTF("BlockData"); out.writeInt(1); out.writeByte(0);
        if (includeEntity) {
            out.writeByte(9); out.writeUTF("Entities");
            out.writeByte(10); out.writeInt(1); // list of 1 compound
            out.writeByte(8); out.writeUTF("Id"); out.writeUTF("minecraft:armor_stand");
            out.writeByte(9); out.writeUTF("Pos"); out.writeByte(6); out.writeInt(3);
            out.writeDouble(0.5); out.writeDouble(0.0); out.writeDouble(0.5);
            out.writeByte(0); // end entity compound
        }
        out.writeByte(0); // end root
        out.flush();
        ByteArrayOutputStream gz = new ByteArrayOutputStream();
        try (GZIPOutputStream gzip = new GZIPOutputStream(gz)) {
            gzip.write(nbt.toByteArray());
        }
        return gz.toByteArray();
    }

    private static void fromBytesEqualsLoad() throws IOException {
        byte[] bytes = Files.readAllBytes(tests.resolve("simple.schem"));
        try (Schematic fromFile = load("simple.schem");
             Schematic fromBytes = Schematic.fromBytes(bytes);
             Schematic endstone = load("endstone.schem")) {
            checkEquals(67, fromFile.width());
            checkEquals(41, fromFile.height());
            checkEquals(47, fromFile.length());
            checkEquals(fromFile.width(), fromBytes.width());
            checkEquals(fromFile.height(), fromBytes.height());
            checkEquals(fromFile.length(), fromBytes.length());
            checkEquals(SchemSearch.search(fromFile, endstone, ALL), SchemSearch.search(fromBytes, endstone, ALL));
        }
    }

    private static void loadFromZip() throws IOException {
        Path zip = Files.createTempFile("schemsearch", ".zip");
        try {
            Files.delete(zip);
            URI uri = URI.create("jar:" + zip.toUri());
            try (FileSystem fs = FileSystems.newFileSystem(uri, Map.of("create", "true"))) {
                Path inside = fs.getPath("/Pattern.schem");
                Files.copy(tests.resolve("Pattern.schem"), inside);
                try (Schematic fromZip = Schematic.load(inside); Schematic random = load("Random.schem")) {
                    checkEquals(List.of(new Match(1, 0, 3, 1.0f)), SchemSearch.search(random, fromZip));
                }
            }
        } finally {
            Files.deleteIfExists(zip);
        }
    }

    private static void loadErrors() {
        expectThrows(IOException.class, () -> load("does-not-exist.schem"));
        expectThrows(IOException.class, () -> Schematic.fromBytes(new byte[] {1, 2, 3}));
        expectThrows(IOException.class, () -> Schematic.fromBytes(new byte[0]));
        expectThrows(NullPointerException.class, () -> Schematic.fromBytes(null));
        expectThrows(NullPointerException.class, () -> Schematic.load(null));
    }

    /** Fills BlockData with 0xFF, a VarInt that never ends, which makes the decoder panic. */
    private static void corruptBlockData() throws IOException {
        byte[] raw;
        try (InputStream in = new GZIPInputStream(Files.newInputStream(tests.resolve("endstone.schem")))) {
            raw = in.readAllBytes();
        }
        byte[] name = "BlockData".getBytes(StandardCharsets.US_ASCII);
        int at = -1;
        for (int i = 0; at < 0 && i + name.length <= raw.length; i++) {
            if (Arrays.equals(raw, i, i + name.length, name, 0, name.length)) {
                at = i + name.length;
            }
        }
        check(at > 0, "BlockData tag not found");
        int len = ByteBuffer.wrap(raw, at, 4).getInt();
        Arrays.fill(raw, at + 4, at + 4 + len, (byte) 0xFF);
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        try (GZIPOutputStream gzip = new GZIPOutputStream(out)) {
            gzip.write(raw);
        }
        Path file = Files.createTempFile("corrupt", ".schem");
        try {
            Files.write(file, out.toByteArray());
            try {
                Schematic.load(file).close();
                throw new AssertionError("corrupt schematic loaded");
            } catch (IOException e) {
                check(e.getMessage().contains(file.getFileName().toString()), "message lacks file name: " + e);
            }
        } finally {
            Files.deleteIfExists(file);
        }
    }

    private static void closedSchematic() throws IOException {
        Schematic simple = load("simple.schem");
        simple.close();
        check(simple.isFreed(), "close() without searches must free at once");
        simple.close();
        Schematic endstone = load("endstone.schem");
        expectThrows(IllegalStateException.class, () -> SchemSearch.search(simple, endstone));
        expectThrows(IllegalStateException.class, () -> SchemSearch.search(endstone, simple));
        checkEquals(List.of(new Match(0, 0, 0, 1.0f)), SchemSearch.search(endstone, endstone));
        // The failed searches above must not leave endstone counted as in use.
        endstone.close();
        check(endstone.isFreed(), "a failed search leaked its count");
    }

    private static void invalidOptions() {
        expectThrows(IllegalArgumentException.class, () -> SearchOptions.DEFAULT.withThreshold(1.0f));
        expectThrows(IllegalArgumentException.class, () -> SearchOptions.DEFAULT.withThreshold(1.5f));
        expectThrows(IllegalArgumentException.class, () -> SearchOptions.DEFAULT.withThreshold(-0.1f));
        expectThrows(IllegalArgumentException.class, () -> SearchOptions.DEFAULT.withThreshold(Float.NaN));
        expectThrows(IllegalArgumentException.class, () -> SearchOptions.DEFAULT.withLimit(-1));
    }

    private static void patternLargerThanSchematic() throws IOException {
        try (Schematic simple = load("simple.schem"); Schematic endstone = load("endstone.schem")) {
            checkEquals(List.of(), SchemSearch.search(endstone, simple));
        }
    }

    private static void sameSchematicTwice() throws IOException {
        try (Schematic endstone = load("endstone.schem")) {
            checkEquals(List.of(new Match(0, 0, 0, 1.0f)), SchemSearch.search(endstone, endstone));
        }
    }

    private static void concurrentSearches() throws Exception {
        try (Schematic pattern = load("endstone.schem")) {
            List<Match> expected;
            try (Schematic simple = load("simple.schem")) {
                expected = SchemSearch.search(simple, pattern, ALL);
            }
            ExecutorService pool = Executors.newFixedThreadPool(8);
            try {
                List<Future<List<Match>>> futures = new ArrayList<>();
                for (int i = 0; i < 32; i++) {
                    futures.add(pool.submit(() -> {
                        try (Schematic simple = load("simple.schem")) {
                            return SchemSearch.search(simple, pattern, ALL);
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

    private static void closeDuringSearch() throws Exception {
        List<Match> expected;
        try (Schematic simple = load("simple.schem"); Schematic endstone = load("endstone.schem")) {
            expected = SchemSearch.search(simple, endstone, ALL);
        }
        ExecutorService pool = Executors.newFixedThreadPool(4);
        try {
            for (int round = 0; round < 20; round++) {
                Schematic simple = load("simple.schem");
                Schematic endstone = load("endstone.schem");
                CountDownLatch started = new CountDownLatch(4);
                List<Future<List<Match>>> futures = new ArrayList<>();
                for (int i = 0; i < 4; i++) {
                    futures.add(pool.submit(() -> {
                        started.countDown();
                        return SchemSearch.search(simple, endstone, ALL);
                    }));
                }
                started.await();
                simple.close();
                endstone.close();
                for (Future<List<Match>> future : futures) {
                    try {
                        // A search that started before close() must finish with the full result.
                        checkEquals(expected, future.get(30, TimeUnit.SECONDS));
                    } catch (ExecutionException e) {
                        // A search that started after close() must be rejected cleanly.
                        check(e.getCause() instanceof IllegalStateException, "unexpected " + e.getCause());
                    }
                }
                expectThrows(IllegalStateException.class, () -> SchemSearch.search(simple, endstone));
                check(simple.isFreed() && endstone.isFreed(), "last search did not free the handles");
            }
        } finally {
            pool.shutdownNow();
        }
    }

    /**
     * Two searches, search(a, b) and search(b, a), each hold their first schematic while a.close()
     * and b.close() run, then try to take their second. A read-write lock deadlocks here.
     */
    private static void swappedSearchesWithClose() throws Exception {
        Schematic a = load("Random.schem");
        Schematic b = load("Pattern.schem");
        CountDownLatch holding = new CountDownLatch(2);
        CountDownLatch closing = new CountDownLatch(1);
        ExecutorService pool = Executors.newFixedThreadPool(4);
        try {
            List<Future<?>> futures = new ArrayList<>();
            futures.add(pool.submit(() -> holdThenAcquire(a, b, holding, closing)));
            futures.add(pool.submit(() -> holdThenAcquire(b, a, holding, closing)));
            holding.await();
            // close() must return while both searches still hold their first schematic.
            pool.submit(a::close).get(10, TimeUnit.SECONDS);
            pool.submit(b::close).get(10, TimeUnit.SECONDS);
            check(!a.isFreed() && !b.isFreed(), "freed while a search held the handle");
            closing.countDown();
            for (Future<?> future : futures) {
                future.get(10, TimeUnit.SECONDS);
            }
            check(a.isFreed() && b.isFreed(), "last release did not free the handles");
        } finally {
            pool.shutdownNow();
        }
    }

    private static Void holdThenAcquire(Schematic first, Schematic second, CountDownLatch holding,
                                        CountDownLatch closing) throws InterruptedException {
        first.acquire();
        try {
            holding.countDown();
            closing.await();
            expectThrows(IllegalStateException.class, second::acquire);
        } finally {
            first.release();
        }
        return null;
    }
}
