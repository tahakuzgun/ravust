# sizes.sh <tool, or - for cargo alone> <name> <git clone of the project> <commit> <commit> ... : builds the commits by turns in one target folder and tells after
# each one what lies there. WORK: an empty folder for all of it. The quiet work is done by hand, so that nothing has to be waited for.
# A debug build of the tool with RAVUST_TEST_CARGO=nobody.exe does not wait for other cargos on the computer. Sizes only, no times.
X=$1; N=$2; P=$3; shift 3; H=$(cd "$(dirname "$0")" && pwd -W); unset RUSTC_WRAPPER; mkdir -p "$WORK/store-$N" "$WORK/temp-$N"
export CARGO_TARGET_DIR="$WORK/target-$N" RAVUST_TEST_CARGO=nobody.exe
[ "$X" != - ] && export RUSTC_WRAPPER="$X" RAVUST_COLD_DIR="$WORK/store-$N" TMP="$WORK/temp-$N" TEMP="$WORK/temp-$N" RAVUST_COLD_PACK=0
for c in "$@"; do
 git -C "$P" checkout -q --detach "$c"; (cd "$P" && cargo build -q 2>&1 | grep -E "^error"); echo "== ${c:0:7}"
 if [ "$X" != - ]; then "$X" tidy-store "$WORK/store-$N"; python "$H/size.py" "$WORK/target-$N" "$WORK/store-$N"; else python "$H/size.py" "$WORK/target-$N"; fi
done
