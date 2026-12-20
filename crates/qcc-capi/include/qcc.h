/* QCC C99 ABI header matching crates/qcc-capi/src/ (ADR-0014). */

#ifndef QCC_CAPI_H
#define QCC_CAPI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * Status codes returned by all fallible QCC C ABI functions.
 */
typedef enum QccStatus {
    QCC_OK = 0,
    QCC_ERR_NULL_POINTER = 1,
    QCC_ERR_INVALID_ARG = 2,
    QCC_ERR_PARSE = 3,
    QCC_ERR_TARGET = 4,
    QCC_ERR_COMPILE = 5,
    QCC_ERR_EMIT = 6,
    QCC_ERR_PANIC = 7
} QccStatus;

typedef struct QccCircuit qcc_circuit_t;
typedef struct QccTarget qcc_target_t;
typedef struct QccLayout qcc_layout_t;
typedef struct QccCompileResult qcc_compile_result_t;

/**
 * C-compatible compilation options.
 */
typedef struct QccCompileOptions {
    uint32_t opt_level;
    bool kak_resynthesis;
    bool elide_swaps;
    bool score_after_kak;
    bool use_vf2_layout;
    bool vf2_post_layout;
    uint32_t routing_candidates;
    uint32_t threads;
    uint64_t seed;
    bool verify;
    uint32_t verify_max_qubits;
} QccCompileOptions;

/**
 * C-compatible compilation metrics summary.
 */
typedef struct QccCompileMetrics {
    size_t initial_gates;
    size_t final_gates;
    size_t cx_count;
    size_t cz_count;
    size_t rzz_count;
    size_t router_swaps_inserted;
    size_t initial_depth;
    size_t final_depth;
    double global_phase;
    double compile_time_ms;
    bool is_legal;
    bool is_verified;
} QccCompileMetrics;

/* Diagnostics & memory management */
char *qcc_version(void);
char *qcc_last_error_message(void);
void qcc_clear_last_error(void);
void qcc_string_free(char *ptr);
QccCompileOptions qcc_compile_options_default(void);

/* Circuit API */
QccStatus qcc_circuit_new(
    const char *name,
    size_t num_qubits,
    size_t num_clbits,
    qcc_circuit_t **out
);
void qcc_circuit_free(qcc_circuit_t *circuit);
QccStatus qcc_circuit_from_qasm(const char *qasm, qcc_circuit_t **out);
QccStatus qcc_circuit_to_qasm(const qcc_circuit_t *circuit, char **out_qasm);
QccStatus qcc_circuit_to_mlir(
    const qcc_circuit_t *circuit,
    uint32_t dialect,
    char **out_mlir
);
QccStatus qcc_circuit_to_qir(
    const qcc_circuit_t *circuit,
    uint32_t profile,
    char **out_qir
);
QccStatus qcc_circuit_add_gate(
    qcc_circuit_t *circuit,
    const char *name,
    const size_t *qubits,
    size_t num_qubits,
    const double *params,
    size_t num_params
);
QccStatus qcc_circuit_add_measure(
    qcc_circuit_t *circuit,
    size_t qubit,
    size_t clbit
);
QccStatus qcc_circuit_add_reset(qcc_circuit_t *circuit, size_t qubit);
QccStatus qcc_circuit_add_barrier(
    qcc_circuit_t *circuit,
    const size_t *qubits,
    size_t num_qubits
);
QccStatus qcc_circuit_set_global_phase(qcc_circuit_t *circuit, double phase_rad);
size_t qcc_circuit_num_qubits(const qcc_circuit_t *circuit);
size_t qcc_circuit_num_clbits(const qcc_circuit_t *circuit);
size_t qcc_circuit_gate_count(const qcc_circuit_t *circuit);
size_t qcc_circuit_depth(const qcc_circuit_t *circuit);
double qcc_circuit_global_phase(const qcc_circuit_t *circuit);

/* Target API */
QccStatus qcc_target_preset(const char *preset, qcc_target_t **out);
QccStatus qcc_target_from_json(const char *json, qcc_target_t **out);
QccStatus qcc_target_to_json(const qcc_target_t *target, char **out_json);
void qcc_target_free(qcc_target_t *target);
size_t qcc_target_num_qubits(const qcc_target_t *target);
QccStatus qcc_target_name(const qcc_target_t *target, char **out_name);
bool qcc_target_is_modular(const qcc_target_t *target);
bool qcc_target_is_zoned(const qcc_target_t *target);

/* Layout API */
void qcc_layout_free(qcc_layout_t *layout);
size_t qcc_layout_num_logical(const qcc_layout_t *layout);
size_t qcc_layout_num_physical(const qcc_layout_t *layout);
QccStatus qcc_layout_get_physical(
    const qcc_layout_t *layout,
    size_t logical_qubit,
    size_t *out_physical
);
QccStatus qcc_layout_get_logical(
    const qcc_layout_t *layout,
    size_t physical_qubit,
    size_t *out_logical
);
QccStatus qcc_layout_to_json(const qcc_layout_t *layout, char **out_json);

/* Compilation & result API */
QccStatus qcc_compile(
    const qcc_circuit_t *circuit,
    const qcc_target_t *target,
    const QccCompileOptions *options,
    qcc_compile_result_t **out_result
);
void qcc_result_free(qcc_compile_result_t *result);
QccStatus qcc_result_physical_circuit(
    const qcc_compile_result_t *result,
    qcc_circuit_t **out_circuit
);
QccStatus qcc_result_initial_layout(
    const qcc_compile_result_t *result,
    qcc_layout_t **out_layout
);
QccStatus qcc_result_final_layout(
    const qcc_compile_result_t *result,
    qcc_layout_t **out_layout
);
QccStatus qcc_result_qasm(const qcc_compile_result_t *result, char **out_qasm);
QccStatus qcc_result_report_json(const qcc_compile_result_t *result, char **out_json);
QccStatus qcc_result_metrics(
    const qcc_compile_result_t *result,
    QccCompileMetrics *out_metrics
);
bool qcc_result_is_legal(const qcc_compile_result_t *result);
bool qcc_result_is_verified(const qcc_compile_result_t *result);
double qcc_result_compile_time_ms(const qcc_compile_result_t *result);

#ifdef __cplusplus
}
#endif

#endif /* QCC_CAPI_H */
