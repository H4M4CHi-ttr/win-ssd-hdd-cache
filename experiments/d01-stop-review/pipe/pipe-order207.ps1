# One observation from 206. S1 and S2 are opaque labels. Both are in scope
# at the evaluation cut; no claim about Windows or a product freshness rule.
$ErrorActionPreference='Stop'
$source=@(Import-Csv -LiteralPath (Join-Path $PSScriptRoot '../results/pipe-reference206.csv') |
    Where-Object { $_.full_range -ceq 'True' -and $_.same_reference -ceq 'True' })
if($source.Count -ne 1 -or $source[0].first -cne $source[0].second -or
   $source[0].first -cne 'LU-A/3/S1' -or $source[0].freshness -cne 'not_assessed'){throw '206 input'}
$read=$source[0].first
$peer='LU-A/3/S2'
# Enumerate both possible orders of this single observation, earliest first.
$orders=@(@($read,$peer),@($peer,$read))
$answers=@(foreach($order in $orders){$order[-1] -ceq $read})
$naive=$source[0].same_reference -ceq 'True' -and $source[0].full_range -ceq 'True'
$wrong=@($answers | Where-Object {$_ -ne $naive}).Count
$decision=if(($answers -contains $true) -and ($answers -contains $false)){'hold'}else{'unanimous'}
if($answers.Count -ne 2 -or $wrong -ne 1 -or $decision -ne 'hold'){throw 'order ambiguity'}
[pscustomobject]@{read=$read;peer=$peer;first_child=$source[0].first;second_child=$source[0].second;
    observed_order='unknown';read_latest_if_S1_before_S2=$answers[0];read_latest_if_S2_before_S1=$answers[1];
    naive_false_positive_orders=$wrong;relative_freshness=$decision}
