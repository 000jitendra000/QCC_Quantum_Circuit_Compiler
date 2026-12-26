# Security Policy

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues or pull requests.

Instead, use **GitHub Private Vulnerability Reporting** to submit a confidential report directly to the maintainers:

- Open a private advisory at: <https://github.com/000jitendra000/QCC_Quantum_Circuit_Compiler/security/advisories/new>

When reporting, please include as much of the following as practical:

- Affected crate/component (`qcc`, `qcc-ftqc`, `qcc-python`, `qcc-wasm`, `qcc-capi`, or CLI) and exact version/commit.
- A minimal reproducer (OpenQASM 3 input, Python snippet, C snippet, or CLI command).
- Expected vs. actual behavior and potential impact (e.g., memory safety issue in `qcc-capi`, parser panic/DoS, arbitrary input handling, or supply-chain concern).

## Response Process

Maintainers will acknowledge private reports promptly, validate the issue, coordinate a fix privately, and publish an advisory once a patched release is available.

## Supported Versions

Security fixes are prioritized for the latest released minor version (`1.1.x`) and the active `main` branch.
