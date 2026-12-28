#!/bin/sh
set -eu
lib=$(dirname "$(dirname "$0")")/lib
export LD_LIBRARY_PATH="$lib"
export QT_PLUGIN_PATH="$lib/qt6/plugins"
exec "$lib/hanni/${0##*/}" "$@"
