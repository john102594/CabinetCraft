#!/bin/sh
# Rebuilds every file in exports/ from kitchen.dcraft. Run from this folder;
# CABINETCRAFT points at the program (default: the release build of this repository).
set -e
CABINETCRAFT=${CABINETCRAFT:-../../target/release/cabinetcraft}
mkdir -p exports
"$CABINETCRAFT" spec     kitchen.dcraft -o exports/parts.csv
"$CABINETCRAFT" smeta    kitchen.dcraft -o exports/estimate.csv
"$CABINETCRAFT" cut      kitchen.dcraft -o exports/cutting.html
"$CABINETCRAFT" cut      kitchen.dcraft -o exports/cutting.pdf
"$CABINETCRAFT" raskroy  kitchen.dcraft -o exports/bazis-raskroy.xml
"$CABINETCRAFT" drawings kitchen.dcraft -o exports/drawings.html
"$CABINETCRAFT" drawings kitchen.dcraft -o exports/drawings.pdf
"$CABINETCRAFT" obj      kitchen.dcraft -o exports/kitchen.obj
"$CABINETCRAFT" b3d      kitchen.dcraft -o exports/kitchen.b3d
