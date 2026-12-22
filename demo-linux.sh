#!/bin/sh
# Runs only the three editions of the original sample supplied with FolioDelta.
set -eu
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
BIN="$ROOT/foliodelta"
if [ ! -x "$BIN" ] && [ -x "$ROOT/target/release/foliodelta" ]; then BIN="$ROOT/target/release/foliodelta"; fi
if [ ! -x "$BIN" ]; then printf '%s\n' "Build with: cargo build --release --locked" >&2; exit 1; fi
STATE=$(mktemp -d "${TMPDIR:-/tmp}/foliodelta-demo.XXXXXXXX") || exit 1
printf '%s\n' "FolioDelta • локальная демонстрация" "Рабочая папка демо: $STATE" "Шаг 1/4: регистрируем первый архив без копирования."
"$BIN" init "$ROOT/fixtures/base.zim" "$STATE"
for n in 1 2; do
    printf '%s\n' "Применяем обновление $n/2…"
    "$BIN" apply "$STATE" "$ROOT/demo/edition-$n.fdp" "$(cat "$ROOT/demo/edition-$n.sha256")"
done
printf '%s\n' 'Строим индекс небольшого демоатласа…'
"$BIN" index "$STATE" || printf '%s\n' 'Индекс недоступен; обычный поиск продолжит работать.'
printf '%s\n' 'Откроется локальная библиотека. Для остановки нажмите Ctrl+C.'
exec "$BIN" serve "$STATE" 0 --open
