#!/bin/sh
set -eu
lib=$(dirname "$(dirname "$0")")/lib
export LD_LIBRARY_PATH="$lib"
export QT_PLUGIN_PATH="$lib/qt6/plugins"
export QTWEBENGINEPROCESS_PATH="$lib/qt6/libexec/QtWebEngineProcess"
export QTWEBENGINE_RESOURCES_PATH="$lib/qt6/resources"
export QTWEBENGINE_LOCALES_PATH="$lib/qt6/translations/qtwebengine_locales"
exec "$lib/hanni/${0##*/}" "$@"
