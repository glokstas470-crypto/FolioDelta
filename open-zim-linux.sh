#!/bin/sh
# User-initiated local library launcher. No download or automatic update.
set -eu
if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
    printf '%s\n' 'Использование: ./open-zim-linux.sh "Мой архив.zim" [--no-browser]' >&2
    exit 2
fi
if [ "$#" -eq 2 ] && [ "$2" != "--no-browser" ]; then
    printf '%s\n' 'Допустимый второй аргумент: --no-browser' >&2
    exit 2
fi
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
BIN="$ROOT/foliodelta"
if [ ! -x "$BIN" ] && [ -x "$ROOT/target/release/foliodelta" ]; then BIN="$ROOT/target/release/foliodelta"; fi
if [ ! -x "$BIN" ]; then
    printf '%s\n' 'Не найден foliodelta. Распакуйте готовый пакет Linux вместе с этим файлом.' >&2
    exit 1
fi
printf '%s\n' 'Локальная библиотека. Оставьте терминал открытым; Ctrl+C остановит чтение.' >&2
if [ "$#" -eq 2 ]; then exec "$BIN" open-zim "$1"; fi
exec "$BIN" open-zim "$1" --open
