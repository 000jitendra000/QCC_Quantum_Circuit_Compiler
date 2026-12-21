CC := gcc
CFLAGS := -std=c99 -Wall -Wextra -Werror
OPTFLAGS := -O2
ASANFLAGS := -fsanitize=address,undefined -fno-omit-frame-pointer -g
CAPI_DIR := ../../crates/qcc-capi
INC := -I $(CAPI_DIR)/include
REL_DIR := $(CAPI_DIR)/target/release
STATIC_LIB := $(REL_DIR)/libqcc_capi.a
SHARED_LIB := $(REL_DIR)/libqcc_capi.so
SYS_LIBS := -lpthread -ldl -lm
BUILD_DIR := build

.PHONY: all run test test-shared asan bench clean

all: $(BUILD_DIR)/qcc_capi_example

$(BUILD_DIR):
	mkdir -p $(BUILD_DIR)

$(BUILD_DIR)/qcc_capi_example: main.c $(STATIC_LIB) | $(BUILD_DIR)
	$(CC) $(CFLAGS) $(OPTFLAGS) $(INC) main.c $(STATIC_LIB) $(SYS_LIBS) -o $@

$(BUILD_DIR)/qcc_capi_example_shared: main.c $(SHARED_LIB) | $(BUILD_DIR)
	$(CC) $(CFLAGS) $(OPTFLAGS) $(INC) main.c -L$(REL_DIR) -lqcc_capi -Wl,-rpath,'$$ORIGIN/../../../crates/qcc-capi/target/release' $(SYS_LIBS) -o $@

$(BUILD_DIR)/qcc_capi_example_asan: main.c $(STATIC_LIB) | $(BUILD_DIR)
	$(CC) $(CFLAGS) $(ASANFLAGS) $(INC) main.c $(STATIC_LIB) $(SYS_LIBS) -o $@

$(BUILD_DIR)/qcc_capi_bench: bench_capi.c $(STATIC_LIB) | $(BUILD_DIR)
	$(CC) $(CFLAGS) $(OPTFLAGS) $(INC) bench_capi.c $(STATIC_LIB) $(SYS_LIBS) -o $@

$(BUILD_DIR)/qcc_capi_bench_shared: bench_capi.c $(SHARED_LIB) | $(BUILD_DIR)
	$(CC) $(CFLAGS) $(OPTFLAGS) $(INC) bench_capi.c -L$(REL_DIR) -lqcc_capi -Wl,-rpath,'$$ORIGIN/../../../crates/qcc-capi/target/release' $(SYS_LIBS) -o $@

run: $(BUILD_DIR)/qcc_capi_example
	./$(BUILD_DIR)/qcc_capi_example

test: $(BUILD_DIR)/qcc_capi_example asan
	./$(BUILD_DIR)/qcc_capi_example >/dev/null

test-shared: $(BUILD_DIR)/qcc_capi_example_shared $(BUILD_DIR)/qcc_capi_example
	./$(BUILD_DIR)/qcc_capi_example > $(BUILD_DIR)/static.out
	./$(BUILD_DIR)/qcc_capi_example_shared > $(BUILD_DIR)/shared.out
	diff -u $(BUILD_DIR)/static.out $(BUILD_DIR)/shared.out
	nm -D --defined-only $(SHARED_LIB) | grep ' T qcc_' | head -n 60

asan: $(BUILD_DIR)/qcc_capi_example_asan
	./$(BUILD_DIR)/qcc_capi_example_asan >/dev/null
	@echo "ASan/UBSan/LSan example PASSED"

bench: $(BUILD_DIR)/qcc_capi_bench
	./$(BUILD_DIR)/qcc_capi_bench

clean:
	rm -rf $(BUILD_DIR)
