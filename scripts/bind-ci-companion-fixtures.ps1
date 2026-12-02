# Bind the checked-in companion to synthetic authority for test runners only.
param([Parameter(Mandatory)][string]$KriticHome)

$ErrorActionPreference = 'Stop'
if (-not [IO.Path]::IsPathFullyQualified($KriticHome)) {
        throw 'The test Kritic home must be absolute.'
}

$homeDirectory = New-Item -ItemType Directory -Path $KriticHome
$wsnhSkill = Join-Path $KriticHome 'wsnh-fixture.md'
$researcherSkill = Join-Path $KriticHome 'researcher-fixture.md'
Set-Content -LiteralPath $wsnhSkill 'Synthetic WSNH authority for offline CI checks.'
Set-Content -LiteralPath $researcherSkill 'Synthetic Researcher authority for offline CI checks.'
$wsnh = Join-Path $PSScriptRoot '../integrations/wsnh'
$python = python -I -B -c 'import sys; print(sys.executable)'
if ($LASTEXITCODE -ne 0) { throw 'Cannot locate the CI Python interpreter' }

function New-CompanionPin($path) {
    return @{
        path = (Get-Item -LiteralPath $path).FullName
        sha256 = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    }
}

@{
    version = 1
    wsnh_contract = 1
    researcher_contract = 1
    python = $python
    wsnh = @{
        skill = New-CompanionPin $wsnhSkill
        companion = New-CompanionPin (Join-Path $wsnh 'companion.py')
        validator = New-CompanionPin (Join-Path $wsnh 'validator.py')
        schema = New-CompanionPin (Join-Path $wsnh 'plan.schema.json')
    }
    researcher = @{
        skill = New-CompanionPin $researcherSkill
    }
} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $KriticHome 'companions.json') -Encoding utf8
$homeDirectory.FullName
