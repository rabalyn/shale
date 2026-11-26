---
title: Learning to cluster sparse graphs
subtitle: A study of spectral methods
author: Ada Lovelace
supervisor: Prof. Charles Babbage
institution: Analytical University, Department of Computing
date: 2026-11-26
---
# Learning to cluster sparse graphs

## Introduction

Spectral clustering groups the nodes of a graph by the eigenvectors of its Laplacian.

## Method

The cost of one run is shown in @tbl:runs.

| Graph | Nodes | Seconds |
| --- | ---: | ---: |
| Small | 1 000 | 0.4 |
| Large | 100 000 | 31 |
: Runs of the method {#tbl:runs}
