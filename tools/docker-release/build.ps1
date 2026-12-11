<#
.SYNOPSIS
  Builds the RG34XX (H700) release zip in Docker, without GitHub Actions.
.PARAMETER Name
  Label for the build; the zip is slot-<Name>-h700.zip. Defaults to "test".
.PARAMETER Ref
  Branch or commit to build. Defaults to the branch currently checked out.
.PARAMETER Reset
  Discard the cached build volume and start from scratch.
#>
param(
    [string]$Name = "test",
    [string]$Ref = "",
    [switch]$Reset
)

$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$outDir = Join-Path $root "dist-release"
$image = "cartbox-release"
$volume = "cartbox-release-work"

function Run-Docker {
    & docker @args
    if ($LASTEXITCODE -ne 0) { throw "docker $($args[0]) failed (exit $LASTEXITCODE)" }
}

& docker info *> $null
if ($LASTEXITCODE -ne 0) { throw "Docker is not running. Start Docker Desktop and try again." }

Push-Location $root
try {
    if (-not $Ref) { $Ref = (git rev-parse --abbrev-ref HEAD).Trim() }
    if ($Ref -eq "HEAD") { $Ref = (git rev-parse HEAD).Trim() }
    if (git status --porcelain) {
        Write-Warning "You have uncommitted changes. Only committed work is built; commit first to include them."
    }
}
finally { Pop-Location }

if ($Reset) { & docker volume rm -f $volume | Out-Null }
New-Item -ItemType Directory -Force $outDir | Out-Null

Write-Host "Preparing the arm64 build image (first run only is slow)..."
Run-Docker build --platform linux/arm64 -t $image (Join-Path $PSScriptRoot ".")

Write-Host "Building '$Ref' as '$Name'. The first build can take over an hour under emulation."
Run-Docker run --rm --platform linux/arm64 `
    -v "${root}:/src:ro" `
    -v "${volume}:/work" `
    -v "${outDir}:/out" `
    $image sh /src/tools/docker-release/build.sh $Name $Ref

Write-Host ""
Write-Host "Done: $(Join-Path $outDir "slot-$Name-h700.zip")"
