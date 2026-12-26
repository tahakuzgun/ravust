# both ways in one target folder, plain first: two.sh <project> <rounds> [more bench.py options]
cd "$(dirname "$0")"; P=$1; N=$2; shift 2
T=$(cygpath -m ../target/release/ravust.exe); git -C projects/$P checkout -q .
python bench.py $P --rounds $N --trace --tag plain --tries 1 --normal "$@"
python bench.py $P --rounds 1 --tag warm --tries 1 --wrapper $T --only leaf,middle,body,comment "$@" > /dev/null
python bench.py $P --rounds $N --tag tool --tries 1 --normal --wrapper $T --env RAVUST_LOG=$(cygpath -m ../tmp)/$P.log "$@"
python table.py plain tool
