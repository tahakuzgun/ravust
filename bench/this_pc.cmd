@echo off
rem Fills the rows of one computer, each project on the same drive: this_pc.cmd <ravust.exe> <sccache.exe> <folder of projects> <folder to work in>
rem About two hours on six cores. A step that is done is not done again. Every tool is measured on this computer.
setlocal
cd /d %~dp0
if not exist "%~4" md "%~4"
set RAVUST_COLD_PACK=0
set AWS_LC_SYS_PREBUILT_NASM=1
set BENCH_PRIORITY=normal
for %%p in (ripgrep names game nushell) do for %%t in (ravust sccache plain) do if not exist "%~4\%%p-%%t.done" (
  python -u -X utf8 cold\compare.py %%p --tools %%t --steps fill,second,second --ravust %1 --sccache %2 --projects-dir %3 --work %4 && echo ok> "%~4\%%p-%%t.done"
)
