# Evidence only. All rows are synthetic, window W1, LU-A connection generation 3.
# The closed issue/packet sets and 1:1 rule are premises, not derived from counts.
$ErrorActionPreference='Stop'
$parent='P/8/91'
$children=@('C1','C2')
$issued=@(
    @{p=$parent;c='C1';id='S/4/101';range='[0,4096)'}
    @{p=$parent;c='C2';id='S/4/102';range='[4096,8192)'}
)
$bindings=@(
    @{id='S/4/101';n='N/9/8'}
    @{id='S/4/102';n='N/9/7'}
)
# Equal statuses and lengths. Notification order is deliberately reversed.
$packets=@(
    @{n='N/9/7';status='ok';bytes=4096}
    @{n='N/9/8';status='ok';bytes=4096}
)
$lower=@(
    @{n='N/9/8';status='ok';bytes=4096}
    @{n='N/9/7';status='ok';bytes=4096}
)
$processed=@(
    @{id='S/4/101';c='C1';producerReturned=$true}
    @{id='S/4/102';c='C2';producerReturned=$true}
)
$parentEvents=foreach($kind in 'decision','returned','accepted','retired'){
    @{p=$parent;kind=$kind;children=$children;status='ok';bytes=8192}
}
function Test-ParentReturn203($events){
    foreach($kind in 'decision','returned','accepted','retired'){
        $one=@($events|Where-Object {$_.kind -ceq $kind})
        if($one.Count -ne 1 -or $one[0].p -cne $parent -or
           ($one[0].children -join '/') -cne 'C1/C2' -or
           $one[0].status -cne 'ok' -or $one[0].bytes -ne 8192){return $false}
    }
    return $true
}
# Diagnostic 208: break only the agreement of parent roster with independent issue population.
# The extra child has an issue and a packet, but no lower terminal or processing receipt.
$case='unlisted_child'
$issued+=@{p=$parent;c='C3';id='S/4/103';range='[0,4096)'}
$bindings+=@{id='S/4/103';n='N/9/9'}
$packets+=@{n='N/9/9';status='ok';bytes=4096}
# 203 lines 40-62 unchanged.
    $links=@($bindings|Where-Object {$case -ne 'missing_C2_binding' -or $_.id -ne 'S/4/102'})
    $terms=@($lower|Where-Object {$case -ne 'missing_C2_terminal' -or $_.n -ne 'N/9/7'})
    $left=@($packets|Where-Object {$links.n -cnotcontains $_.n})
    $unbound=@($issued|Where-Object {$links.id -cnotcontains $_.id})
    $state=@{}
    foreach($child in $children){
        $i=@($issued|Where-Object {$_.p -ceq $parent -and $_.c -ceq $child})
        if($i.Count -ne 1){throw 'issue population'}
        $b=@($links|Where-Object {$_.id -ceq $i[0].id})
        if(!$b.Count){
            # Uniqueness under the stated premises does not create direct evidence.
            $state[$child]=if($unbound.Count -eq 1 -and $left.Count -eq 1){'inference_only'}else{'unbound'}
            continue
        }
        if($b.Count -ne 1 -or @($links|Where-Object {$_.n -ceq $b[0].n}).Count -ne 1){throw 'binding collision'}
        $n=@($packets|Where-Object {$_.n -ceq $b[0].n})
        $t=@($terms|Where-Object {$_.n -ceq $b[0].n})
        $p=@($processed|Where-Object {$_.id -ceq $i[0].id -and $_.c -ceq $child -and $_.producerReturned})
        $state[$child]=if($n.Count -eq 1 -and $t.Count -eq 1 -and $p.Count -eq 1 -and
            $t[0].status -ceq $n[0].status -and $t[0].bytes -eq $n[0].bytes){'confirmed'}else{'terminal_unconfirmed'}
    }
    $all=$state.Count -eq $children.Count -and @($state.Values|Where-Object {$_ -ne 'confirmed'}).Count -eq 0
    $returned=Test-ParentReturn203 $parentEvents
# Full population equality is necessary. Equality alone cannot rule out common loss.
$listed=@($parentEvents[0].children)
$actual=@($issued|Where-Object p -CEQ $parent)
$outside=@($actual|Where-Object {$listed -cnotcontains $_.c})
$missing=@($listed|Where-Object {$actual.c -cnotcontains $_})
$equal=$outside.Count -eq 0 -and $missing.Count -eq 0 -and $actual.Count -eq $listed.Count -and
    @($listed|Sort-Object -CaseSensitive -Unique).Count -eq $listed.Count -and
    @($actual.id|Sort-Object -CaseSensitive -Unique).Count -eq $actual.Count
$guarded=$equal -and $all
if(!$all -or !$returned -or $guarded -or $outside.Count -ne 1 -or $outside[0].c -cne 'C3' -or
    $lower.n -ccontains 'N/9/9' -or $processed.c -ccontains 'C3'){throw 'counterexample not isolated'}
[pscustomobject]@{parent=$parent;declared=($listed -join '/');issued=($actual.c -join '/');outside=$outside[0].c;
    C1=$state.C1;C2=$state.C2;parent_return_seen=$returned;original_all=$all;guarded_all=$guarded;verdict='hold'}
