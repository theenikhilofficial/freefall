@echo off
rem Start the bundled WindowsFall brain (upstream: Freefall) on ws://127.0.0.1:8765 (loopback only).
rem Then, in another terminal: windowsfall --text "..." [--private APP]
"%~dp0brain\python\python.exe" -B -m freefall.cli serve %*
