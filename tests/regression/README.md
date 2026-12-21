# Regression tests

Add a minimized fixture here with its expected output or diagnostic codes
whenever a reported bug or observed failure is fixed. Keep the reproducer
next to its expectation, include the seed for generated cases, and run it
through the normal conformance and native-execution paths.

Ownership stress, deep destruction, UTF-8 search and numerical-extreme cases
live here with their expected stdout. Generated property tests keep fixed
seeds in [the property runner](../integration/property.py); a failure is
dumped under `build/reports/property-failures/` with its seed, then minimized
into a permanent fixture here.
