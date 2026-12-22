# Delta to 205 only. No READ or WRITE operations. Each symbol denotes one
# entire 4096-byte block in a closed synthetic set of immutable snapshots.
# Connection generation 3 does not encode content version. No freshness policy.
$ErrorActionPreference='Stop'
$prior=@(Import-Csv -LiteralPath (Join-Path $PSScriptRoot '../results/pipe-read205.csv') |
    Where-Object case -eq 'reverse_full')
if($prior.Count -ne 1 -or $prior[0].unique_bytes -ne '8192' -or
   $prior[0].full_range -ne 'True' -or $prior[0].children_ended -ne '2'){throw '205 precondition'}
$images=@{'LU-A/3/S1'='AB';'LU-A/3/S2'='CD'}
foreach($tail in 'LU-A/3/S1','LU-A/3/S2'){
    $parts=@(
        [pscustomobject]@{child='C2';lo=4096;hi=8192;binding=$tail}
        [pscustomobject]@{child='C1';lo=0;hi=4096;binding='LU-A/3/S1'}
    )
    $p=@($parts|Sort-Object lo)
    $full=$p[0].lo -eq 0 -and $p[0].hi -eq $p[1].lo -and $p[1].hi -eq 8192
    $same=$images.ContainsKey($p[0].binding) -and $p[0].binding -ceq $p[1].binding
    # Separate oracle checks whether the assembled value occurs in either image.
    $value=([string]$images[$p[0].binding][0])+([string]$images[$p[1].binding][1])
    $matchesImage=$images.Values -ccontains $value
    if(!$full -or $same -ne $matchesImage -or $same -ne ($tail -ceq 'LU-A/3/S1')){throw 'reference check'}
    [pscustomobject]@{first=$p[0].binding;second=$p[1].binding;full_range=$full;
        same_reference=$same;assembled=$value;matches_fixture_image=$matchesImage;freshness='not_assessed'}
}
