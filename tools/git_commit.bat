@echo off
rem Commit everything on a new branch and push it -> tools\git_out.txt
cd /d "%~dp0.."
(
git switch -c discord-accounts
git add -A
git status --short
git commit -F tools\commit_msg.txt
git push -u origin discord-accounts
echo == result
git log --oneline -2
git status -sb
) > tools\git_out.txt 2>&1
