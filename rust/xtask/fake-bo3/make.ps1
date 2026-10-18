# Builds a fake BO3 install and a data folder pointing at it, for driving builds end to end with Chase.
#   powershell -File xtask/fake-bo3/make.ps1
# Then: $env:BLACKBIRD_DATA_DIR = "<cargo target>\blackbird-fake\fake-data"; chase launch app
# Nothing here touches a real install or %APPDATA%\Blackbird.
#   -Data <folder>  writes the data folder there instead (Chase keeps a pristine copy there; see chase.toml).
param([string]$Data)
$ErrorActionPreference = 'Stop'
$rust = Resolve-Path "$PSScriptRoot\..\.."
# The cargo target folder may be shared by every workspace (build.target-dir), so ask cargo and keep to a subfolder.
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else {
    (cargo metadata --format-version 1 --no-deps --offline --manifest-path (Join-Path $rust 'Cargo.toml') | ConvertFrom-Json).target_directory
}
$root = Join-Path $target 'blackbird-fake'
New-Item -ItemType Directory -Force $root | Out-Null
$game = Join-Path $root 'fake-bo3'
$data = if ($Data) { $Data } else { Join-Path $root 'fake-data' }
$exe = Join-Path $root 'fake-tool.exe'

rustc -O --edition 2024 "$PSScriptRoot\fake_tool.rs" -o $exe

foreach ($dir in 'bin', 'gdtdb', 'usermaps\zm_fake\zone_source', 'usermaps\zm_fake\gdts', 'mods\fake_mod\zone_source', 'map_source\zm', 'share\raw\maps\zm', 'deffiles') {
    New-Item -ItemType Directory -Force (Join-Path $game $dir) | Out-Null
}
foreach ($tool in 'BlackOps3.exe', 'bin\linker_modtools.exe', 'bin\cod2map64.exe', 'bin\radiant_modtools.exe', 'bin\dragon.exe', 'gdtdb\gdtdb.exe') {
    Copy-Item $exe (Join-Path $game $tool) -Force
}
Set-Content (Join-Path $game 'bin\converter_gdt_dirs_0.txt') "usermaps`r`nmods" -NoNewline
Set-Content (Join-Path $game 'usermaps\zm_fake\zone_source\zm_fake.zone') '>level.script'
Set-Content (Join-Path $game 'usermaps\zm_fake\gdts\zm_fake.gdt') '{}'
Set-Content (Join-Path $game 'map_source\zm\zm_fake.map') 'iwmap 4'
Set-Content (Join-Path $game 'mods\fake_mod\zone_source\core_mod.zone') '>mod'

New-Item -ItemType Directory -Force $data | Out-Null
$escaped = $game.Replace('\', '\\')
$settings = @"
{
  "GamePath": "$escaped",
  "ToolsPath": "$escaped",
  "LastActiveProject": "map:zm_fake",
  "UseDragon": true
}
"@
Set-Content (Join-Path $data 'settings.json') $settings -NoNewline
Write-Output "fake install: $game"
Write-Output "data folder:  $data"
