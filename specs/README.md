# Specs

All specs for AI to generate code.

## Index

- [rjs-prd.md](rjs-prd.md) - Product Requirements Document: goals, non-goals, crate structure, requirements
- [rjs-design.md](rjs-design.md) - Architecture Design: value representation, object model, GC, bytecode, parser, interpreter, modules, regexp
- [rjs-impl-plan.md](rjs-impl-plan.md) - Implementation Plan: phased roadmap from foundation through Test262 compliance
- [test262-compliance.md](test262-compliance.md) - Test262 Compliance: root cause analysis of all 2851 tests, 9-phase fix plan with task breakdown
- [missing-features-impl-plan.md](missing-features-impl-plan.md) - Phased plan for the seven remaining gaps (generators, classes, real Promise queue, TypedArray methods, Date, tagged templates, GC integration)
- [gap-analysis.md](gap-analysis.md) - Gap Analysis: line-by-line comparison of QuickJS-ng (77K LoC) vs rjs (22K LoC), all missing subsystems documented
- [remaining-gaps-impl-plan.md](remaining-gaps-impl-plan.md) - Comprehensive remaining gaps analysis: feature-by-feature comparison across language features, built-ins, object model, error handling, scoping, and test262 compliance with priority-ordered roadmap
- [full-parity-impl-plan.md](full-parity-impl-plan.md) - Full parity implementation plan: exhaustive gap analysis (12710 pass, 5006 fail, 2754 skip), 12-phase roadmap covering test runner fixes, parser/runtime bugs, built-in methods, property descriptors, early errors, eval, RegExp, Proxy/Reflect, async/await, modules, WeakMap/WeakSet, and edge cases
