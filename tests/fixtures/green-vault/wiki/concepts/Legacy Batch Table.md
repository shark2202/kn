---
title: "Legacy Batch Table"
type: concept
description: "Unpartitioned daily batch table, kept only for the historical record."
status: deprecated
superseded_by: "/wiki/concepts/Partition Pruning.md"
tags:
  - analytics/storage
generated:
  by: "kn/0.1.0"
  at: "2026-01-01T00:00:00Z"
---

# Legacy Batch Table

Nightly appends into one unpartitioned table: every filtered query scans the whole table.
Superseded by [Partition Pruning](Partition%20Pruning.md).
