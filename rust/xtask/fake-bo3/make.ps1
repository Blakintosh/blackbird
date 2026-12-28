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

# Only what changed is written: a run costs no compile, and a virus scanner still reading a fresh .exe can't fail it.
$source = "$PSScriptRoot\fake_tool.rs"
if (-not (Test-Path $exe) -or (Get-Item $exe).LastWriteTimeUtc -lt (Get-Item $source).LastWriteTimeUtc) {
    rustc -O --edition 2024 $source -o $exe
    if ($LASTEXITCODE -ne 0) { throw "The fake tool didn't compile." }
}
$built = Get-Item $exe

foreach ($dir in 'bin', 'gdtdb', 'usermaps\zm_fake\zone_source', 'usermaps\zm_fake\gdts', 'mods\fake_mod\zone_source', 'map_source\zm', 'share\raw\maps\zm', 'deffiles') {
    New-Item -ItemType Directory -Force (Join-Path $game $dir) | Out-Null
}
foreach ($tool in 'BlackOps3.exe', 'bin\linker_modtools.exe', 'bin\cod2map64.exe', 'bin\radiant_modtools.exe', 'bin\dragon.exe', 'bin\hexagon.exe', 'gdtdb\gdtdb.exe') {
    $to = Get-Item (Join-Path $game $tool) -ErrorAction SilentlyContinue
    if ($to -and $to.LastWriteTimeUtc -eq $built.LastWriteTimeUtc -and $to.Length -eq $built.Length) { continue }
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

# Two installed modules (one with a switch, one development-only with two) and an empty catalogue, so nothing here
# asks the network.
$hash = [bigint]::Parse('14695981039346656037')
foreach ($b in [Text.Encoding]::UTF8.GetBytes((Resolve-Path $game).Path.TrimEnd('\').ToLowerInvariant().Replace('/', '\'))) {
    $hash = (($hash -bxor $b) * 1099511628211) % [bigint]::Pow(2, 64)
}
$registry = Join-Path $data "BO3ModTools\components\$(([uint64]$hash).ToString('x16'))"
New-Item -ItemType Directory -Force $registry | Out-Null
Set-Content (Join-Path $data 'BO3ModTools\catalogue.json') '{"releases":[]}' -NoNewline
function Add-Module($id, $name, $scope, $settings) {
    $dll = "bin/$id/$id.dll"
    New-Item -ItemType Directory -Force (Join-Path $game "bin\$id") | Out-Null
    Set-Content (Join-Path $game $dll) 'MZ' -NoNewline
    $module = @{
        id = $id; name = $name; summary = "The fake $name module."; install = $game
        runtime = @{
            api = 1; scope = $scope; dll = @{ source = $dll; deployName = "$id.dll" }
            loader = @{ mode = 'standard'; rawfile = "ui/t7/utility/$($id)_loader.lua"; export = 'init'; phase = 'normal'; order = 1 }
        }
        contributes = @{ blackbird = @{
            api = 1; projectKey = $id
            settings = @($settings.GetEnumerator() | ForEach-Object {
                @{ id = $_.Key; type = 'boolean'; scope = 'project'; default = $false; label = $_.Value }
            })
            build = @(@{ stage = 'link'; when = @{ anySettingTrue = @($settings.Keys) }; effect = @{ type = 'runtimeModule'; module = $id } })
        } }
    }
    Set-Content (Join-Path $registry "$id.json") ($module | ConvertTo-Json -Depth 9) -NoNewline
}
Add-Module 'weapon-tech' 'Weapon Tech' 'both' ([ordered]@{ enabled = 'Weapon Tech' })
Add-Module 'livewire' 'Livewire' 'dev-only' ([ordered]@{ hotReload = 'Hot Reload'; gscDebug = 'GSC Debugger' })
Write-Output "fake install: $game"
Write-Output "data folder:  $data"
