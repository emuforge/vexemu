#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p spv
glslc -O decay.vert -o spv/decay.vert.spv
glslc -O decay.frag -o spv/decay.frag.spv
glslc -O beam.vert -o spv/beam.vert.spv
glslc -O beam.frag -o spv/beam.frag.spv
glslc -O composite.comp -o spv/composite.comp.spv
