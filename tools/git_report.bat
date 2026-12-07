@echo off
rem Git report for Claude: status, recent commits, remote state -> tools\git_out.txt
cd /d "%~dp0.."
(
echo == branch
git branch -vv
echo == fetch
git fetch origin 2^>^&1
echo == status
git status --porcelain=v1 -b
echo == log
git log --oneline -8
echo == ahead/behind
git rev-list --left-right --count main...origin/main
echo == identity
git config user.name
git config user.email
) > tools\git_out.txt 2>&1
