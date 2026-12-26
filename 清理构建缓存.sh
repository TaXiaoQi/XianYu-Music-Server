#!/usr/bin/env bash
# ============================================================
#   弦予音乐服务端 · 一键清理脚本（Linux/macOS）
#   Windows 同功能脚本：清理构建缓存.bat
#   说明：
#     - 永远不碰 server/uploads/（用户数据）、server/data/（业务数据）、
#       releases/、.git
# ============================================================
set -u

cd "$(dirname "$0")" || exit 1
ROOT="$(pwd)"

ASSUME_YES=0
for arg in "$@"; do
  case "$arg" in
    --yes|-y) ASSUME_YES=1 ;;
    -h|--help)
      sed -n '2,9p' "$0" | sed 's/^# \{0,2\}//'
      exit 0
      ;;
  esac
done

size_of() {
  if [ -e "$1" ]; then du -sh "$1" 2>/dev/null | cut -f1; else echo "-"; fi
}

echo "============================================"
echo "  弦予音乐服务端 · 一键清理"
echo "  项目目录：$ROOT"
echo "============================================"
echo

ITEMS=()
[ -d "$ROOT/server/target" ] && ITEMS+=("$ROOT/server/target|Rust 后端构建缓存（cargo target）")
[ -d "$ROOT/server/data/debug" ] && ITEMS+=("$ROOT/server/data/debug|本地调试临时存储")
[ -d "$ROOT/admin-web/dist" ] && ITEMS+=("$ROOT/admin-web/dist|前端构建输出 dist")
[ -d "$ROOT/admin-web/node_modules/.vite" ] && ITEMS+=("$ROOT/admin-web/node_modules/.vite|Vite 开发缓存")
for f in "$ROOT"/admin-web/*.tsbuildinfo; do
  [ -f "$f" ] && ITEMS+=("$f|TypeScript 增量编译缓存（vue-tsc -b 产物）")
done

if [ ${#ITEMS[@]} -eq 0 ]; then
  echo "没有发现可清理的内容，环境已是干净状态。"
  exit 0
fi

echo "将清理以下内容："
echo
for item in "${ITEMS[@]}"; do
  path="${item%%|*}"; desc="${item#*|}"
  printf "  · %-14s %s\n" "$(size_of "$path")" "$desc"
done
echo
echo "保留不动：server/uploads/、server/data（除 debug）、releases/、.git"
echo

if [ "$ASSUME_YES" -ne 1 ]; then
  printf "确认清理？[y/N] "
  read -r answer
  case "$answer" in
    y|Y|yes|YES) ;;
    *) echo "已取消。"; exit 0 ;;
  esac
  echo
fi

STEP=0
TOTAL=${#ITEMS[@]}
for item in "${ITEMS[@]}"; do
  STEP=$((STEP + 1))
  path="${item%%|*}"; desc="${item#*|}"
  echo "[$STEP/$TOTAL] 清理：$desc"
  rm -rf "$path"
  echo "      完成"
done

echo
echo "============================================"
echo "  清理完成！重新构建："
echo "    bash start-server-linux.sh（或 cargo build）"
echo "============================================"
