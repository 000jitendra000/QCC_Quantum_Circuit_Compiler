#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

#include "qcc.h"

static void test_version_and_null_safety(void) {
    char *ver = qcc_version();
    assert(ver != NULL);
    assert(strcmp(ver, "1.0.0") == 0);
    qcc_string_free(ver);

    qcc_string_free(NULL);
    qcc_circuit_free(NULL);
    qcc_target_free(NULL);
    qcc_layout_free(NULL);
    qcc_result_free(NULL);
    qcc_clear_last_error();
    assert(qcc_last_error_message() == NULL);

    assert(qcc_circuit_num_qubits(NULL) == 0);
    assert(qcc_circuit_num_clbits(NULL) == 0);
    assert(qcc_circuit_gate_count(NULL) == 0);
    assert(qcc_circuit_depth(NULL) == 0);
    assert(qcc_circuit_global_phase(NULL) == 0.0);
    assert(qcc_target_num_qubits(NULL) == 0);
    assert(!qcc_target_is_modular(NULL));
    assert(!qcc_target_is_zoned(NULL));
    assert(qcc_layout_num_logical(NULL) == 0);
    assert(qcc_layout_num_physical(NULL) == 0);
    assert(!qcc_result_is_legal(NULL));
    assert(!qcc_result_is_verified(NULL));
    assert(qcc_result_compile_time_ms(NULL) == 0.0);

    qcc_circuit_t *c = NULL;
    assert(qcc_circuit_from_qasm(NULL, &c) == QCC_ERR_NULL_POINTER);
    char *err = qcc_last_error_message();
    assert(err != NULL);
    qcc_string_free(err);
    qcc_clear_last_error();
    assert(qcc_last_error_message() == NULL);

    qcc_target_t *t = NULL;
    assert(qcc_target_preset(NULL, &t) == QCC_ERR_NULL_POINTER);
    qcc_compile_result_t *r = NULL;
    assert(qcc_compile(NULL, NULL, NULL, &r) == QCC_ERR_NULL_POINTER);
}

static void test_builder_and_compile_qft4(void) {
    qcc_circuit_t *c = NULL;
    assert(qcc_circuit_new("qft4_c", 4, 0, &c) == QCC_OK);
    assert(qcc_circuit_num_qubits(c) == 4);

    const double pi = 3.14159265358979323846;
    for (size_t i = 0; i < 4; ++i) {
        assert(qcc_circuit_add_gate(c, "h", &i, 1, NULL, 0) == QCC_OK);
        for (size_t j = i + 1; j < 4; ++j) {
            double theta = pi / (double)(1u << (j - i));
            double half = theta * 0.5;
            size_t pair[2] = {i, j};
            assert(qcc_circuit_add_gate(c, "rz", &i, 1, &half, 1) == QCC_OK);
            assert(qcc_circuit_add_gate(c, "rz", &j, 1, &half, 1) == QCC_OK);
            assert(qcc_circuit_add_gate(c, "cx", pair, 2, NULL, 0) == QCC_OK);
            double neg_half = -half;
            assert(qcc_circuit_add_gate(c, "rz", &j, 1, &neg_half, 1) == QCC_OK);
            assert(qcc_circuit_add_gate(c, "cx", pair, 2, NULL, 0) == QCC_OK);
        }
    }
    assert(qcc_circuit_set_global_phase(c, 0.5) == QCC_OK);
    assert(fabs(qcc_circuit_global_phase(c) - 0.5) < 1e-12);

    qcc_target_t *t = NULL;
    assert(qcc_target_preset("linear:4", &t) == QCC_OK);
    assert(qcc_target_num_qubits(t) == 4);

    char *tname = NULL;
    assert(qcc_target_name(t, &tname) == QCC_OK);
    assert(strcmp(tname, "linear_4") == 0);
    qcc_string_free(tname);

    QccCompileOptions opts = qcc_compile_options_default();
    opts.threads = 1;
    qcc_compile_result_t *res = NULL;
    assert(qcc_compile(c, t, &opts, &res) == QCC_OK);
    assert(qcc_result_is_legal(res));
    assert(qcc_result_is_verified(res));

    QccCompileMetrics m;
    assert(qcc_result_metrics(res, &m) == QCC_OK);
    assert(m.is_legal);
    assert(m.is_verified);
    assert(m.cx_count > 0);
    assert(m.final_depth > 0);

    qcc_circuit_t *phys = NULL;
    assert(qcc_result_physical_circuit(res, &phys) == QCC_OK);
    assert(qcc_circuit_num_qubits(phys) == 4);
    assert(qcc_circuit_gate_count(phys) == m.final_gates);

    qcc_layout_t *init_l = NULL;
    qcc_layout_t *final_l = NULL;
    assert(qcc_result_initial_layout(res, &init_l) == QCC_OK);
    assert(qcc_result_final_layout(res, &final_l) == QCC_OK);
    for (size_t lq = 0; lq < 4; ++lq) {
        size_t pq = 999;
        size_t back = 999;
        assert(qcc_layout_get_physical(final_l, lq, &pq) == QCC_OK);
        assert(pq < 4);
        assert(qcc_layout_get_logical(final_l, pq, &back) == QCC_OK);
        assert(back == lq);
    }

    char *ljson = NULL;
    assert(qcc_layout_to_json(final_l, &ljson) == QCC_OK);
    assert(ljson != NULL && strlen(ljson) > 10);
    qcc_string_free(ljson);

    char *qasm = NULL;
    assert(qcc_result_qasm(res, &qasm) == QCC_OK);
    assert(strstr(qasm, "OPENQASM 3.0") != NULL);
    qcc_string_free(qasm);

    char *mlir_ref = NULL;
    assert(qcc_circuit_to_mlir(phys, 0, &mlir_ref) == QCC_OK);
    assert(strstr(mlir_ref, "!qcc.qubit") != NULL);
    qcc_string_free(mlir_ref);

    char *mlir_val = NULL;
    assert(qcc_circuit_to_mlir(phys, 1, &mlir_val) == QCC_OK);
    assert(strstr(mlir_val, "!qcc.val_qubit") != NULL);
    qcc_string_free(mlir_val);

    assert(qcc_circuit_to_mlir(phys, 9, &mlir_val) == QCC_ERR_INVALID_ARG);

    char *qir_base = NULL;
    assert(qcc_circuit_to_qir(phys, 0, &qir_base) == QCC_OK);
    assert(strstr(qir_base, "base_profile") != NULL);
    assert(strstr(qir_base, "%Qubit*") == NULL);
    assert(strstr(qir_base, "%Result*") == NULL);
    qcc_string_free(qir_base);

    char *qir_adapt = NULL;
    assert(qcc_circuit_to_qir(phys, 1, &qir_adapt) == QCC_OK);
    assert(strstr(qir_adapt, "adaptive_profile") != NULL);
    qcc_string_free(qir_adapt);

    assert(qcc_circuit_to_qir(phys, 9, &qir_adapt) == QCC_ERR_INVALID_ARG);

    char *rep = NULL;
    assert(qcc_result_report_json(res, &rep) == QCC_OK);
    assert(strstr(rep, "linear_4") != NULL);
    qcc_string_free(rep);

    qcc_layout_free(init_l);
    qcc_layout_free(final_l);
    qcc_circuit_free(phys);
    qcc_result_free(res);
    qcc_target_free(t);
    qcc_circuit_free(c);
}

static void test_presets_and_non_unitary(void) {
    const char *presets[] = {
        "linear:4",
        "ring:5",
        "grid:2x3",
        "heavy_hex_27",
        "heavy_hex_65",
        "heavy_hex_127",
        "heavy_hex_133",
        "heavy_hex_133_fractional",
        "heavy_hex_156",
        "heavy_hex_156_fractional",
        "heron_line_5_fractional"
    };
    const size_t expected_q[] = {4, 5, 6, 27, 65, 127, 133, 133, 156, 156, 5};
    for (size_t i = 0; i < sizeof(presets) / sizeof(presets[0]); ++i) {
        qcc_target_t *t = NULL;
        assert(qcc_target_preset(presets[i], &t) == QCC_OK);
        assert(qcc_target_num_qubits(t) == expected_q[i]);
        qcc_target_free(t);
    }

    qcc_circuit_t *c = NULL;
    assert(qcc_circuit_new("bell_meas", 2, 2, &c) == QCC_OK);
    assert(qcc_circuit_num_clbits(c) == 2);
    size_t q0 = 0;
    size_t pair[2] = {0, 1};
    assert(qcc_circuit_add_gate(c, "h", &q0, 1, NULL, 0) == QCC_OK);
    assert(qcc_circuit_add_gate(c, "cx", pair, 2, NULL, 0) == QCC_OK);
    assert(qcc_circuit_add_measure(c, 0, 0) == QCC_OK);
    assert(qcc_circuit_add_measure(c, 1, 1) == QCC_OK);
    assert(qcc_circuit_add_reset(c, 0) == QCC_OK);

    /* Verify barrier builder + OpenQASM emission separately */
    qcc_circuit_t *cb = NULL;
    assert(qcc_circuit_new("barrier_rt", 2, 0, &cb) == QCC_OK);
    assert(qcc_circuit_add_gate(cb, "h", &q0, 1, NULL, 0) == QCC_OK);
    assert(qcc_circuit_add_barrier(cb, pair, 2) == QCC_OK);
    char *bqasm = NULL;
    assert(qcc_circuit_to_qasm(cb, &bqasm) == QCC_OK);
    assert(strstr(bqasm, "barrier") != NULL);
    qcc_string_free(bqasm);
    qcc_circuit_free(cb);

    qcc_target_t *t = NULL;
    assert(qcc_target_preset("heavy_hex_27", &t) == QCC_OK);

    char *tjson = NULL;
    assert(qcc_target_to_json(t, &tjson) == QCC_OK);
    qcc_target_t *t2 = NULL;
    assert(qcc_target_from_json(tjson, &t2) == QCC_OK);
    qcc_string_free(tjson);
    assert(qcc_target_num_qubits(t2) == 27);

    qcc_compile_result_t *res = NULL;
    QccStatus st = qcc_compile(c, t2, NULL, &res);
    if (st != QCC_OK) {
        char *msg = qcc_last_error_message();
        fprintf(stderr, "qcc_compile failed (status=%d): %s\n", (int)st, msg ? msg : "(none)");
        qcc_string_free(msg);
    }
    assert(st == QCC_OK);
    assert(qcc_result_is_legal(res));
    assert(qcc_result_compile_time_ms(res) >= 0.0);

    qcc_result_free(res);
    qcc_target_free(t2);
    qcc_target_free(t);
    qcc_circuit_free(c);
}

static void test_negative_error_codes(void) {
    qcc_circuit_t *c = NULL;
    assert(qcc_circuit_from_qasm("OPENQASM 3.0; bad_token ???", &c) == QCC_ERR_PARSE);
    assert(qcc_circuit_from_qasm("OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nh q[0];\n", &c) == QCC_OK);

    size_t oob = 9;
    assert(qcc_circuit_add_gate(c, "x", &oob, 1, NULL, 0) == QCC_ERR_INVALID_ARG);
    double inf = INFINITY;
    size_t q0 = 0;
    assert(qcc_circuit_add_gate(c, "rz", &q0, 1, &inf, 1) == QCC_ERR_INVALID_ARG);

    qcc_target_t *t = NULL;
    assert(qcc_target_preset("does_not_exist", &t) == QCC_ERR_TARGET);
    assert(qcc_target_from_json("{bad json", &t) == QCC_ERR_TARGET);
    assert(qcc_target_preset("ring:3", &t) == QCC_OK);

    QccCompileOptions opts = qcc_compile_options_default();
    opts.opt_level = 4;
    qcc_compile_result_t *res = NULL;
    assert(qcc_compile(c, t, &opts, &res) == QCC_ERR_INVALID_ARG);

    opts = qcc_compile_options_default();
    opts.routing_candidates = 0;
    assert(qcc_compile(c, t, &opts, &res) == QCC_ERR_INVALID_ARG);

    qcc_target_free(t);
    qcc_circuit_free(c);
}

int main(void) {
    test_version_and_null_safety();
    test_builder_and_compile_qft4();
    test_presets_and_non_unitary();
    test_negative_error_codes();
    printf("QCC C99 API ASan/UBSan test suite PASSED\n");
    return 0;
}
