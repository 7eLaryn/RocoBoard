#!/bin/sh
# Build the optional component without changing the installed copy.
set -eu
cd "$(dirname "$0")"
CC="${CC:-x86_64-w64-mingw32-gcc}"
mkdir -p out
"$CC" -shared -O2 -o out/wpcap.dll wpcap_raw.c -lws2_32 -liphlpapi
echo "built out/wpcap.dll"
