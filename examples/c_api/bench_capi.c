#define _POSIX_C_SOURCE 200809L

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "qcc.h"

static double now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1000.0 + (double)ts.tv_nsec * 1e-6;
}

static int cmp_double(const void *a, const void *b) {
    double da = *(const double *)a;
    double db = *(const double *)b;
    return (da > db) - (da < db);
}

static uint64_t splitmix64(uint64_t *state) {
    *state += 0x9e3779b97f4a7c15ULL;
    uint64_t z = *state;
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
    return z ^ (z >> 31);
}

static qcc_circuit_t *build_qft4(void) {
    qcc_circuit_t *c = NULL;
    if (qcc_circuit_new("qft4", 4, 0, &c) != QCC_OK) {
        fprintf(stderr, "failed to create qft4\n");
        exit(1);
    }
    const double pi = 3.14159265358979323846;
    for (size_t i = 0; i < 4; ++i) {
        qcc_circuit_add_gate(c, "h", &i, 1, NULL, 0);
        for (size_t j = i + 1; j < 4; ++j) {
            double half = 0.5 * (pi / (double)(1u << (j - i)));
            double neg_half = -half;
            size_t pair[2] = {i, j};
            qcc_circuit_add_gate(c, "rz", &i, 1, &half, 1);
            qcc_circuit_add_gate(c, "rz", &j, 1, &half, 1);
            qcc_circuit_add_gate(c, "cx", pair, 2, NULL, 0);
            qcc_circuit_add_gate(c, "rz", &j, 1, &neg_half, 1);
            qcc_circuit_add_gate(c, "cx", pair, 2, NULL, 0);
        }
    }
    return c;
}

/* Matches WP8a / v0.6.0 / v0.8.5 deterministic layered random 2Q benchmark generator. */
static qcc_circuit_t *build_layered_random(const char *name, size_t n_qubits, size_t target_cx, uint64_t seed) {
    qcc_circuit_t *c = NULL;
    if (qcc_circuit_new(name, n_qubits, 0, &c) != QCC_OK) {
        fprintf(stderr, "failed to create %s\n", name);
        exit(1);
    }
    uint64_t rng = seed;
    size_t cx_added = 0;
    size_t layer = 0;
    while (cx_added < target_cx) {
        for (size_t q = 0; q < n_qubits; ++q) {
            double a = (double)(splitmix64(&rng) % 6283) / 1000.0;
            qcc_circuit_add_gate(c, "rz", &q, 1, &a, 1);
            if (((q + layer) & 1u) == 0u) {
                qcc_circuit_add_gate(c, "h", &q, 1, NULL, 0);
            }
        }
        for (size_t k = 0; k < n_qubits / 2 && cx_added < target_cx; ++k) {
            size_t ctrl = (size_t)(splitmix64(&rng) % n_qubits);
            size_t targ = (size_t)(splitmix64(&rng) % n_qubits);
            if (ctrl == targ) {
                targ = (targ + 1) % n_qubits;
            }
            size_t pair[2] = {ctrl, targ};
            qcc_circuit_add_gate(c, "cx", pair, 2, NULL, 0);
            cx_added += 1;
        }
        layer += 1;
    }
    return c;
}

static void run_bench_case(
    const char *label,
    const char *target_spec,
    qcc_circuit_t *(*make_circuit)(void),
    int trials,
    int is_last
) {
    qcc_target_t *target = NULL;
    if (qcc_target_preset(target_spec, &target) != QCC_OK) {
        fprintf(stderr, "target preset failed for %s\n", target_spec);
        exit(1);
    }
    QccCompileOptions opts = qcc_compile_options_default();
    opts.threads = 1;
    opts.seed = 42;
    opts.verify = false; /* Match apples-to-apples large-n compilation timing. */

    /* Warmup run */
    {
        qcc_circuit_t *cw = make_circuit();
        qcc_compile_result_t *rw = NULL;
        if (qcc_compile(cw, target, &opts, &rw) != QCC_OK || !qcc_result_is_legal(rw)) {
            fprintf(stderr, "warmup failed for %s\n", label);
            exit(1);
        }
        qcc_result_free(rw);
        qcc_circuit_free(cw);
    }

    double *rust_ms = (double *)malloc((size_t)trials * sizeof(double));
    double *compile_ms = (double *)malloc((size_t)trials * sizeof(double));
    double *full_ms = (double *)malloc((size_t)trials * sizeof(double));
    QccCompileMetrics last_m;
    memset(&last_m, 0, sizeof(last_m));

    for (int t = 0; t < trials; ++t) {
        double t0 = now_ms();
        qcc_circuit_t *c = make_circuit();
        qcc_compile_result_t *res = NULL;
        double tc0 = now_ms();
        if (qcc_compile(c, target, &opts, &res) != QCC_OK) {
            fprintf(stderr, "compile failed for %s\n", label);
            exit(1);
        }
        double tc1 = now_ms();
        if (qcc_result_metrics(res, &last_m) != QCC_OK || !last_m.is_legal) {
            fprintf(stderr, "illegal result for %s\n", label);
            exit(1);
        }
        char *qasm = NULL;
        if (qcc_result_qasm(res, &qasm) != QCC_OK) {
            fprintf(stderr, "qasm emit failed for %s\n", label);
            exit(1);
        }
        qcc_string_free(qasm);
        qcc_result_free(res);
        qcc_circuit_free(c);
        double t1 = now_ms();

        rust_ms[t] = last_m.compile_time_ms;
        compile_ms[t] = tc1 - tc0;
        full_ms[t] = t1 - t0;
    }

    qsort(rust_ms, (size_t)trials, sizeof(double), cmp_double);
    qsort(compile_ms, (size_t)trials, sizeof(double), cmp_double);
    qsort(full_ms, (size_t)trials, sizeof(double), cmp_double);
    int mid = trials / 2;
    int p95 = (int)ceil(0.95 * (double)trials) - 1;
    if (p95 < 0) p95 = 0;
    if (p95 >= trials) p95 = trials - 1;

    printf("    {\"workload\": \"%s\", \"target\": \"%s\", \"cx\": %zu, \"depth\": %zu, "
           "\"swaps\": %zu, \"legal\": %s, "
           "\"rust_median_ms\": %.4f, \"rust_p95_ms\": %.4f, "
           "\"compile_median_ms\": %.4f, \"compile_min_ms\": %.4f, \"compile_max_ms\": %.4f, \"compile_p95_ms\": %.4f, "
           "\"full_median_ms\": %.4f, \"full_p95_ms\": %.4f}%s\n",
           label, target_spec, last_m.cx_count, last_m.final_depth,
           last_m.router_swaps_inserted, last_m.is_legal ? "true" : "false",
           rust_ms[mid], rust_ms[p95],
           compile_ms[mid], compile_ms[0], compile_ms[trials - 1], compile_ms[p95],
           full_ms[mid], full_ms[p95], is_last ? "" : ",");

    free(rust_ms);
    free(compile_ms);
    free(full_ms);
    qcc_target_free(target);
}

static qcc_circuit_t *make_hh27(void) { return build_layered_random("hh27_200", 27, 200, 1027); }
static qcc_circuit_t *make_hh65(void) { return build_layered_random("hh65_500", 65, 500, 1065); }
static qcc_circuit_t *make_hh127(void) { return build_layered_random("hh127_1000", 127, 1000, 1127); }

int main(void) {
    char *ver = qcc_version();
    printf("{\n  \"qcc_capi_version\": \"%s\",\n  \"trials\": 5,\n  \"results\": [\n", ver ? ver : "unknown");
    qcc_string_free(ver);

    run_bench_case("qft_4", "linear:4", build_qft4, 5, 0);
    run_bench_case("heavy_hex_27", "heavy_hex_27", make_hh27, 5, 0);
    run_bench_case("heavy_hex_65", "heavy_hex_65", make_hh65, 5, 0);
    run_bench_case("heavy_hex_127", "heavy_hex_127", make_hh127, 5, 1);

    printf("  ]\n}\n");
    return 0;
}
