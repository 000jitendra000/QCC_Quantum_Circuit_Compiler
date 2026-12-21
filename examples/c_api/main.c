#include <stdio.h>
#include <stdlib.h>

#include "qcc.h"

static void check_ok(QccStatus status, const char *step) {
    if (status != QCC_OK) {
        char *err = qcc_last_error_message();
        fprintf(stderr, "ERROR during %s (status=%d): %s\n",
                step, (int)status, err ? err : "(no detail)");
        qcc_string_free(err);
        exit(1);
    }
}

static void print_prefix(const char *title, const char *text, size_t max_chars) {
    size_t n = 0;
    printf("\n--- %s ---\n", title);
    while (text[n] != '\0' && n < max_chars) {
        putchar(text[n]);
        ++n;
    }
    if (text[n] != '\0') {
        printf("\n... (truncated)\n");
    } else if (n == 0 || text[n - 1] != '\n') {
        putchar('\n');
    }
}

int main(void) {
    char *ver = qcc_version();
    printf("QCC C99 API Example (libqcc_capi %s)\n", ver ? ver : "unknown");
    qcc_string_free(ver);

    qcc_circuit_t *circuit = NULL;
    check_ok(qcc_circuit_new("qft4_example", 4, 0, &circuit), "qcc_circuit_new");

    const double pi = 3.14159265358979323846;
    for (size_t i = 0; i < 4; ++i) {
        check_ok(qcc_circuit_add_gate(circuit, "h", &i, 1, NULL, 0), "add h");
        for (size_t j = i + 1; j < 4; ++j) {
            double half = 0.5 * (pi / (double)(1u << (j - i)));
            double neg_half = -half;
            size_t pair[2] = {i, j};
            check_ok(qcc_circuit_add_gate(circuit, "rz", &i, 1, &half, 1), "add rz");
            check_ok(qcc_circuit_add_gate(circuit, "rz", &j, 1, &half, 1), "add rz");
            check_ok(qcc_circuit_add_gate(circuit, "cx", pair, 2, NULL, 0), "add cx");
            check_ok(qcc_circuit_add_gate(circuit, "rz", &j, 1, &neg_half, 1), "add rz");
            check_ok(qcc_circuit_add_gate(circuit, "cx", pair, 2, NULL, 0), "add cx");
        }
    }

    qcc_target_t *target = NULL;
    check_ok(qcc_target_preset("heavy_hex_27", &target), "qcc_target_preset");

    QccCompileOptions opts = qcc_compile_options_default();
    opts.threads = 1;
    opts.seed = 42;

    qcc_compile_result_t *result = NULL;
    check_ok(qcc_compile(circuit, target, &opts, &result), "qcc_compile");

    QccCompileMetrics m;
    check_ok(qcc_result_metrics(result, &m), "qcc_result_metrics");
    printf("Metrics: gates %zu -> %zu | cx=%zu cz=%zu rzz=%zu swaps=%zu | depth %zu -> %zu | legal=%d\n",
           m.initial_gates, m.final_gates, m.cx_count, m.cz_count, m.rzz_count,
           m.router_swaps_inserted, m.initial_depth, m.final_depth, (int)m.is_legal);

    qcc_layout_t *init_layout = NULL;
    qcc_layout_t *final_layout = NULL;
    check_ok(qcc_result_initial_layout(result, &init_layout), "qcc_result_initial_layout");
    check_ok(qcc_result_final_layout(result, &final_layout), "qcc_result_final_layout");
    printf("Initial layout:");
    for (size_t q = 0; q < 4; ++q) {
        size_t p = 0;
        check_ok(qcc_layout_get_physical(init_layout, q, &p), "get initial physical");
        printf(" q%zu->p%zu", q, p);
    }
    printf("\nFinal layout:  ");
    for (size_t q = 0; q < 4; ++q) {
        size_t p = 0;
        check_ok(qcc_layout_get_physical(final_layout, q, &p), "get final physical");
        printf(" q%zu->p%zu", q, p);
    }
    putchar('\n');

    qcc_circuit_t *phys = NULL;
    check_ok(qcc_result_physical_circuit(result, &phys), "qcc_result_physical_circuit");

    char *qasm = NULL;
    check_ok(qcc_result_qasm(result, &qasm), "qcc_result_qasm");
    print_prefix("OpenQASM 3 (snippet)", qasm, 320);

    char *mlir_ref = NULL;
    check_ok(qcc_circuit_to_mlir(phys, 0, &mlir_ref), "qcc_circuit_to_mlir(ref)");
    print_prefix("MLIR Imperative Ref (snippet)", mlir_ref, 320);

    char *mlir_val = NULL;
    check_ok(qcc_circuit_to_mlir(phys, 1, &mlir_val), "qcc_circuit_to_mlir(value)");
    print_prefix("MLIR SSA Value (snippet)", mlir_val, 320);

    char *qir_base = NULL;
    check_ok(qcc_circuit_to_qir(phys, 0, &qir_base), "qcc_circuit_to_qir(base)");
    print_prefix("QIR 2.0 Base Profile (snippet)", qir_base, 360);

    qcc_string_free(qir_base);
    qcc_string_free(mlir_val);
    qcc_string_free(mlir_ref);
    qcc_string_free(qasm);
    qcc_circuit_free(phys);
    qcc_layout_free(final_layout);
    qcc_layout_free(init_layout);
    qcc_result_free(result);
    qcc_target_free(target);
    qcc_circuit_free(circuit);
    printf("\nQCC C99 example completed cleanly.\n");
    return 0;
}
