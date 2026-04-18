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
- [full-parity-impl-plan.md](full-parity-impl-plan.md) - Final parity implementation plan: exhaustive analysis of all 9,081 remaining test262 failures (27,031 pass / 37,255 total). 22 root cause themes (A-V) grouped into 12 implementation phases. Key gaps: regex literal parsing (~800 tests), built-in property model (~1,400 tests), early error detection (735 tests), Iterator helpers (354 tests), for-of control flow (118 tests), with statement scoping (124 tests), TypedArray/ArrayBuffer completeness (~500 tests), Promise/Class/Async edge cases (~640 tests)
- [varref-closure-design.md](varref-closure-design.md) - VarRef closure capture architecture: QuickJS-style indirection cells for proper closure variable sharing, block scoping, arrow this, and loop capture. 5-phase implementation plan with ~550 estimated test262 impact
- [skip-elimination-plan.md](skip-elimination-plan.md) - Exhaustive skip elimination and failure resolution plan (27,999 pass / 6,645 fail / 2,611 skip). Analyzes all 27 UNSUPPORTED_FEATURES entries and all failure root causes. Identifies 3 stale skips (iterator-helpers, FinalizationRegistry, WeakRef) for immediate removal (+450 tests), 1 missing skip (joint-iteration), and categorizes 6,645 failures into 22 root cause groups across 5 implementation tiers targeting 87.7% pass rate
- [parity-100-plan.md](parity-100-plan.md) - 100% Test262 parity plan from 78.4% baseline (29,439 pass / 7,178 fail / 949 skip): 20 cascading root-cause fixes (A1–A20) ordered by leverage, followed by per-directory cleanup (Phase B) and final skip elimination (Phase C). Target: ≥99.5% pass on curated runnable set.
