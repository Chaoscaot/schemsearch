# schemsearch
### A *simple* CLI tool to search in Sponge Schematic files

---

## WARNING: This is a work in progress and is really simple right now. It will be improved in the future.
| Feature                   | Status |
|---------------------------|--------|
| Block search              | ✅      |
| Block data less search    | ✅      |
| Tile entities data search | ✅      |
| Entities search           | ✅      |

---

## Reasoning
As a Developer of the [SteamWar.de Minecraft server](https://steamwar.de) we needed a way to search for schematics that contain a specific pattern.
Focused on "competitive Redstone building" stealing of other players techniques is a big problem, so this is a little side project of mine.

---

## Usage
The tool takes a pattern as it's first parameter, this should be a valid Sponge V2 Schematic File.
The second parameter is a list of schematics or directories to search in.
```bash
schemsearch-cli <pattern> <schematic...>
```

### Examples
Simple search
```bash
schemsearch-cli tests/endstone.schem tests/simple.schem
```

To opt into OpenCL scanning, install an OpenCL 1.2 runtime and device driver, then run

```bash
schemsearch-cli --opencl tests/gray_castle_complex.schem tests/warships
```

The CLI prefers a GPU and can use another available OpenCL device. It compiles the scan program once per invocation, so short searches may run faster on the default CPU path. If initialization fails, the CLI exits with an error. If a scan fails, the CLI warns on stderr and retries that schematic on the CPU.

Library callers can reuse a single `schemsearch_lib::OpenClSearcher` across threads. No OpenCL SDK is needed to build the project.

### Help
The rest of the valid parameters can be found by using the help command.
```bash
schemsearch-cli --help
```

---

## Roadmap
A list of features that are planned to be implemented in the future. In order of priority.

- [ ] Use AVX2 for faster search
- [x] Tile entities data search
- [x] Entities search
- [ ] McEdit Schematic support

---

## Building
This project is build using Rust for the CLI and library. It can be built using Cargo.
```bash
cargo build --release
```

### Java (JNI)
`schemsearch-java` exposes the search to Java 17+ through JNI. Build the native library and `target/java/schemsearch.jar` with
```bash
make java
```
then put `target/release/libschemsearch_java.so` (`.dylib` on macOS, `schemsearch_java.dll` on Windows) on `java.library.path`:
```java
SchemSearch.loadLibrary(); // or SchemSearch.load(Path.of("/path/to/libschemsearch_java.so"))

try (Schematic pattern = Schematic.load(Path.of("pattern.schem"));
     Schematic schematic = Schematic.load(Path.of("build.schem"))) {
    List<Match> matches = SchemSearch.search(schematic, pattern, SearchOptions.DEFAULT.withThreshold(0.95f));
}
```
`Schematic.fromBytes` parses a schematic held in memory. A loaded pattern can be shared by searches on several threads; `close()` never blocks and frees the native memory once running searches finish. Like the CLI, `SearchOptions.DEFAULT` compares block states, block entity data, and entities and returns at most 50 matches; `withIgnoreBlockEntities(true)` and `withIgnoreEntities(true)` opt out, and `withLimit(0)` removes the limit. On Java 24+ pass `--enable-native-access=ALL-UNNAMED` to silence the native access warning. The JVM binds a native library to one class loader, so reloading a plugin that loaded it fails with `UnsatisfiedLinkError`; restart the server instead. Run the tests with `make java-test`.

### Features: schemsearch-sql
This feature is not enabled by default as it is a specific implementation for the SteamWar.de Minecraft server.
**You shouldn't enable this feature unless you know what you are doing.**

---

## License
This project is licensed under the AGPL-3.0 License. See the [LICENSE](LICENSE.txt) file for details.
