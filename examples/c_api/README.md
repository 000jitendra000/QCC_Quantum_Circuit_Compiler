# QCC C99 API Example (`examples/c_api/`)

Standalone C99 consumer project demonstrating QCC's isolated C ABI (`crates/qcc-capi/`, `ADR-0014`):

- Queries `qcc_version()`
- Builds a 4-qubit QFT circuit and compiles onto `heavy_hex_27`
- Reads `QccCompileMetrics`, `initial_layout`, `final_layout`, OpenQASM 3, dual-dialect MLIR (`ref` / `value`), and QIR 2.0 (`base_profile`)
- Releases every handle and string cleanly (`0` leaks under ASan/LSan/UBSan)

## Prerequisites

Build the release `qcc-capi` artifacts offline first:

```bash
cargo build --release --offline --manifest-path crates/qcc-capi/Cargo.toml
```

This produces both:
- Static library: `crates/qcc-capi/target/release/libqcc_capi.a`
- Shared library: `crates/qcc-capi/target/release/libqcc_capi.so`
- Public C99/C++ header: `crates/qcc-capi/include/qcc.h`

## Offline `Makefile` Verification (Verified with `gcc` + `make`)

```bash
make -C examples/c_api run          # Static build & run
make -C examples/c_api test         # Static + ASan/UBSan/LSan check
make -C examples/c_api test-shared  # Shared (cdylib) build, byte-identical diff, nm -D check
make -C examples/c_api bench        # Release C ABI benchmark (CLOCK_MONOTONIC, 5 trials)
make -C examples/c_api clean        # Remove build/ artifacts
```

## CMake Integration (`CMakeLists.txt`)

```bash
cmake -S examples/c_api -B examples/c_api/build-cmake
cmake --build examples/c_api/build-cmake
./examples/c_api/build-cmake/qcc_capi_example
```

To link dynamically against `libqcc_capi.so`, pass `-DQCC_LINK_SHARED=ON`.

> **Environment Note**: `cmake` was not installed in the offline verification environment used for Phase 126; `CMakeLists.txt` is provided as a standard consumer template, while all builds and ASan/UBSan checks were executed directly via `Makefile` and `gcc`.
