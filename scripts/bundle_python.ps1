# The Windows twin of bundle_python.sh: put a Python that needs nothing from the machine inside the app,
# app/src-tauri/resources/python (ignored by git). It is uv's managed CPython for Windows x64 (a relocatable build)
# without the parts a bot never uses, plus the `truefill` library with its compiled core. The installed app runs
# bots with python\python.exe from its own folder (`app/src-tauri/src/lib.rs` looks for it first).
#
#   pwsh scripts/bundle_python.ps1
#   cd app; bunx tauri build --bundles nsis --config src-tauri/tauri.bundle.conf.json
#
# Needs uv, Rust with the MSVC tools, and nothing else. `.github/workflows/windows.yml` runs it on GitHub.
$ErrorActionPreference = 'Stop'
# exit codes are read by hand below (robocopy answers 1 when it copied files)
$PSNativeCommandUseErrorActionPreference = $false
Set-Location (Join-Path $PSScriptRoot '..')
$Ver = '3.13'
$Py = "cpython-$Ver-windows-x86_64-none"
$Out = 'app/src-tauri/resources/python'

uv python install $Py
if ($LASTEXITCODE) { throw "uv could not install $Py" }
$Bin = (uv python find --managed-python $Py | Select-Object -First 1).Trim()
if ($LASTEXITCODE -or -not $Bin) { throw "no managed Python $Ver" }
# the interpreter's own home, not an environment made from it (an environment only links back to this machine)
$Src = (& $Bin -I -c 'import sys, os; print(os.path.realpath(sys.base_prefix))').Trim()
if (Test-Path (Join-Path $Src 'pyvenv.cfg')) { throw "$Src is an environment, not a Python" }
if (-not (Test-Path (Join-Path $Src 'Lib/os.py'))) { throw "no managed Python $Ver at $Src" }

if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force $Out | Out-Null
# the interpreter and its standard library; not its tests, Tk, IDLE, pip, the C headers, the import libraries,
# the scripts folder (its launchers hold a path of the machine that built this) or debug symbols
$skipDirs = @('__pycache__') + (@('include', 'libs', 'tcl', 'Scripts', 'share', 'Lib\test', 'Lib\idlelib', 'Lib\tkinter',
  'Lib\turtledemo', 'Lib\ensurepip', 'Lib\site-packages') | ForEach-Object { Join-Path $Src $_ })
robocopy $Src $Out /E /NFL /NDL /NJH /NJS /NP /XD @skipDirs /XF _tkinter.pyd 'tcl*.dll' 'tk*.dll' '*.pdb' '*.lib' | Out-Null
if ($LASTEXITCODE -ge 8) { throw "robocopy could not copy $Src ($LASTEXITCODE)" }
$global:LASTEXITCODE = 0
$Site = Join-Path $Out 'Lib/site-packages'
New-Item -ItemType Directory -Force $Site | Out-Null

# the library: one wheel (abi3: the same compiled core for every Python from 3.10), unpacked into site-packages
if (Test-Path target/wheels) { Remove-Item -Recurse -Force target/wheels }
uvx maturin build --release -i $Bin --out target/wheels
if ($LASTEXITCODE) { throw 'the wheel did not build' }
$Wheel = (Get-ChildItem target/wheels -Filter 'truefill-*.whl' | Select-Object -First 1).FullName
& (Join-Path $Out 'python.exe') -I -m zipfile -e $Wheel $Site
if ($LASTEXITCODE) { throw "the wheel could not be unpacked" }

# it must work with nothing from this machine: no environment, no user site, another working directory
$Root = (Resolve-Path $Out).Path
$Check = Join-Path ([IO.Path]::GetTempPath()) "truefill-bundle-check-$PID.py"
@'
import os, sys, platform, truefill, truefill._core as core
root = os.path.normcase(os.path.realpath(sys.argv[1]))
used = [sys.executable, sys.base_prefix, os.__file__, truefill.__file__, core.__file__]
out = [p for p in used if not (os.path.normcase(os.path.realpath(p)) + os.sep).startswith(root + os.sep)]
assert not out, 'not from the bundle: %s' % out
print('truefill', truefill.__version__, 'on', sys.version.split()[0], platform.machine(), 'all from the bundle')
'@ | Set-Content -Encoding utf8 $Check
Push-Location ([IO.Path]::GetPathRoot($Root))
try {
  foreach ($v in 'PYTHONHOME', 'PYTHONPATH', 'VIRTUAL_ENV') { Remove-Item "Env:$v" -ErrorAction SilentlyContinue }
  & (Join-Path $Root 'python.exe') -I $Check $Root
  if ($LASTEXITCODE) { throw 'the bundled Python does not run the library on its own' }
} finally { Pop-Location; Remove-Item $Check -ErrorAction SilentlyContinue }
$mb = (Get-ChildItem $Out -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
'size {0:N0} MB' -f $mb
