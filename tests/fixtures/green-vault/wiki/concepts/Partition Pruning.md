---
title: "Partition Pruning"
type: concept
description: "A query that filters on the partitioning column reads only the matching partitions."
status: stable
tags:
  - analytics/storage
  - bigquery/partitioning
sources:
  - id: brief
    resource: "/raw/brief.md"
    title: "Storage Layout Brief"
generated:
  by: "kn/0.1.0"
  at: "2026-01-01T00:00:00Z"
verified:
  - by: "human:maintainer"
    at: "2026-01-02T00:00:00Z"
x-kc-complements:
  - "[[BigQuery]]"
---

# Partition Pruning

Filtering on the partitioning column lets the engine skip partitions it cannot match.[^brief]

The layout choice is recorded in [BigQuery](../entities/BigQuery.md); the deprecated
alternative is [Legacy Batch Table](Legacy%20Batch%20Table.md).
