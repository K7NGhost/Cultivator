# Research notes

No new dependency is justified for the first milestone: SQLx, SQLite, SHA-256 and evidence readers are already present.

- [Kaitai Struct](https://kaitai.io/): declarative binary layouts, useful after deterministic structure validation; compiler/runtime licensing varies by component. Cross-platform code generation adds toolchain and specification maintenance costs; deferred.
- [FormatFuzzer licensing](https://github.com/uds-se/FormatFuzzer/blob/master/LICENSE): generation/validation experiments, not semantic proof. Core GPL, generated C++ public domain exception; compiler/toolchain integration needs separate assessment. Deferred.
- [Hypothesis](https://hypothesis.readthedocs.io/en/latest/tutorial/introduction.html): generative input testing and shrinking, useful for future declarative parser robustness. Python development dependency only if adopted; no production dependency now.
- [NIST CFReDS](https://www.nist.gov/itl/csd/secure-systems-and-applications/computer-forensics-tool-testing-program-cftt/cfreds): reference datasets and dataset creation resources, appropriate for held-out testing. Dataset terms and ground truth must be checked individually; no benchmark outcomes claimed.
- Ghidra, angr and bulk_extractor: deferred evaluation. Binary reverse engineering, symbolic execution and feature extraction may inform later milestones; licensing/platform/security/integration research remains open. They are not dependencies or capabilities of this MVP.

Security research backlog: hostile schemas/virtual tables, indirect prompt injection, process and filesystem isolation across Windows/Linux/macOS, WAL consistency, archive bombs, parser specificity and schema evolution. Model text is interpretation, never source evidence. A Python environment alone provides no isolation.

## Generated-code isolation research

[Microsoft AppContainer isolation](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation) and [launch requirements](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer) identify capability-based restrictions for filesystem/network access. AppContainer setup, evidence ACL assignment, child-process policy and limit/escape tests would require a dedicated Windows implementation and adversarial validation. Existing Job Objects alone do not establish filesystem/network isolation. This is an implementation inference, not a tested Cultivator capability.

[Docker run controls](https://docs.docker.com/engine/containers/run/) provide resource/security options, but a container design must separately validate network denial, read-only mounts, process limits, credentials, daemon access and host exposure. Installing Docker or declaring a venv does not prove isolation. No Docker dependency or generated-code executor was added. Linux/macOS sandbox designs remain to be researched and tested.

[bulk_extractor installation](https://github.com/simsong/bulk_extractor/wiki/Installing-bulk_extractor/99f83fbc701e8498efe71cb8b5d8c18b3976a902) describes Windows/Linux/macOS builds; its [COPYING](https://github.com/simsong/bulk_extractor/blob/main/COPYING) requires component/license review before distribution integration. It may inform deterministic feature extraction, but is not installed or used as an evidence oracle here.

Research interpretation: declarative identity extraction avoids executing arbitrary model-authored programs and is the appropriate early-development boundary. This does not replace the separate work needed to sandbox future generated code or establish forensic semantics.
