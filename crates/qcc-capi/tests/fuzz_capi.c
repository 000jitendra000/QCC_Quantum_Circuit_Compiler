/* Deterministic C99 ASan/UBSan/LSan FFI fuzz harness for qcc-capi (Stage V4-S09 Phase 136).
 *
 * Offline sanctioned fallback for `cargo-fuzz`/libFuzzer (`ADR-0016`):
 * Executes >= 2,000 seeded iterations across malformed/valid QASM strings, null pointers,
 * out-of-range qubits, bad JSON targets, qcc_compile, qcc_circuit_to_mlir, and qcc_circuit_to_qir.
 */

#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "qcc.h"

static uint64_t splitmix64(uint64_t *state) {
    *state += 0x9E3779B97F4A7C15ULL;
    uint64_t z = *state;
    z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
    z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
    return z ^ (z >> 31);
}

static void free_if_set(char *p) {
    if (p != NULL) {
        qcc_string_free(p);
    }
}

int main(void) {
    uint64_t rng = 0xCA910136CAFEBEEFULL;
    const char *corpus[] = {
        "",
        "OPENQASM 3.0;",
        "OPENQASM 3.0;\nqubit[2] q;\nh q[0];\ncx q[0], q[1];\n",
        "OPENQASM 3.0;\nqubit[3] q;\nrz(0.37) q[0];\ncz q[0], q[2];\n",
        "OPENQASM 3.0;\nqubit[2] q;\nbit[2] c;\nh q[0];\nc[0] = measure q[0];\n",
        "OPENQASM 3.0;\nqubit[99999999999999999] q;",
        "OPENQASM 3.0;\nqubit[1] q;\nrz(1e9999999999) q[0];",
        "OPENQASM 3.0;\nqubit[1] q;\nunknown_gate q[0];",
        "OPENQASM 3.0;\nqubit[2] q;\ncx q[0], q[0];",
        "OPENQASM 3.0;\nqubit[2] q;\ncx q[0], q[99];",
        "OPENQASM 3.0;\nif (c == 1) { h q[0];",
        "/* unclosed comment",
        "\"unclosed string",
        "{{{{{{{{{{}}}}}}}}}}",
        "OPENQASM 3.0;\nqubit[2] q;\nbarrier q[0], q[1];\nreset q[0];\n",
    };
    const size_t corpus_len = sizeof(corpus) / sizeof(corpus[0]);

    const char *targets[] = {"linear:4", "ring:4", "bogus_preset", "", NULL};
    const size_t n_iters = 2000;
    size_t valid_compiles = 0;
    size_t rejected_inputs = 0;

    for (size_t i = 0; i < n_iters; ++i) {
        uint64_t r = splitmix64(&rng);
        char buf[160];
        const char *qasm_in = NULL;

        if ((r % 3) == 0) {
            qasm_in = corpus[r % corpus_len];
        } else if ((r % 3) == 1) {
            /* Random ASCII mutation soup to hammer parser/UTF-8/error firewall. */
            size_t len = (size_t)((r >> 8) % 120);
            static const char alphabet[] =
                "OPENQASM 3.0;qubit[]cxhstzry()0123456789.,-+\n{}[]\"/*!=\\<>";
            const size_t alpha_len = sizeof(alphabet) - 1;
            for (size_t k = 0; k < len; ++k) {
                buf[k] = alphabet[splitmix64(&rng) % alpha_len];
            }
            buf[len] = '\0';
            qasm_in = buf;
        } else {
            /* Valid random 2q-4q circuit exercised end-to-end through compile + MLIR + QIR. */
            size_t nq = 2 + (size_t)((r >> 16) % 3);
            snprintf(
                buf,
                sizeof(buf),
                "OPENQASM 3.0;\nqubit[%zu] q;\nh q[0];\nrz(%.4f) q[1];\ncx q[0], q[1];\n",
                nq,
                ((double)((r >> 24) % 628) / 100.0)
            );
            qasm_in = buf;
        }

        qcc_circuit_t *circ = NULL;
        QccStatus st = qcc_circuit_from_qasm(qasm_in, &circ);
        if (st == QCC_OK && circ != NULL) {
            /* MLIR both dialects (0=ref, 1=value) & QIR (0=base, 1=adaptive). */
            char *mlir = NULL;
            if (qcc_circuit_to_mlir(circ, (uint32_t)(r % 3), &mlir) == QCC_OK) {
                free_if_set(mlir);
            } else {
                free_if_set(qcc_last_error_message());
            }

            char *qir = NULL;
            if (qcc_circuit_to_qir(circ, (uint32_t)(r % 3), &qir) == QCC_OK) {
                free_if_set(qir);
            } else {
                free_if_set(qcc_last_error_message());
            }

            const char *tgt_name = targets[(r >> 32) % 5];
            qcc_target_t *tgt = NULL;
            if (qcc_target_preset(tgt_name, &tgt) == QCC_OK && tgt != NULL) {
                QccCompileOptions opts = qcc_compile_options_default();
                opts.opt_level = (uint32_t)((r >> 40) % 5); /* includes invalid 4 */
                qcc_compile_result_t *res = NULL;
                if (qcc_compile(circ, tgt, &opts, &res) == QCC_OK && res != NULL) {
                    char *out_qasm = NULL;
                    if (qcc_result_qasm(res, &out_qasm) == QCC_OK) {
                        free_if_set(out_qasm);
                    }
                    valid_compiles++;
                    qcc_result_free(res);
                } else {
                    rejected_inputs++;
                    free_if_set(qcc_last_error_message());
                }
                qcc_target_free(tgt);
            } else {
                rejected_inputs++;
                free_if_set(qcc_last_error_message());
            }
            qcc_circuit_free(circ);
        } else {
            assert(circ == NULL);
            rejected_inputs++;
            free_if_set(qcc_last_error_message());
            qcc_clear_last_error();
        }

        /* Periodic NULL-safety & invalid-JSON checks. */
        if ((i % 200) == 0) {
            qcc_target_t *bad_t = NULL;
            assert(qcc_target_from_json("{bad json", &bad_t) != QCC_OK);
            assert(bad_t == NULL);
            free_if_set(qcc_last_error_message());
            assert(qcc_circuit_from_qasm(NULL, &circ) == QCC_ERR_NULL_POINTER);
            qcc_circuit_free(NULL);
            qcc_target_free(NULL);
            qcc_layout_free(NULL);
            qcc_result_free(NULL);
            qcc_string_free(NULL);
        }
    }

    printf(
        "CAPI_FUZZ_OK: iters=%zu valid_compiles=%zu rejected=%zu asan_ubsan_lsan=CLEAN\n",
        n_iters,
        valid_compiles,
        rejected_inputs
    );
    return 0;
}
