# Four synthetic views of one trace. No access to Windows or original receipts.
$ErrorActionPreference='Stop'
$header=@{version=1;kind='synthetic';window='W1';device='LU-A';connection=3}
# Same header inherited by every row. Issuer/run/sequence and notifier/run/sequence
# are distinct namespaces. Event ordering below is synthetic, not wall time.
$issue='S/4/101'; $notice='N/9/7'; $parent='P/8/91'; $child='C1'; $slot='Q/3/2'
# Independent fixture premises for the issue and notification populations only.
$seal=@{window='W1';closed=$true;carryIn=0;carryOut=0;late=0;split=0;cancel=0;retry=0;perIssue=1;issues=@($issue);notices=@($notice)}
$trace=@(
    @{src='S';seq=1;event='reserve';id=$issue;p=$parent;c=$child;range='[0,4096)';slot=$slot}
    @{src='B';seq=1;event='binding';id=$issue;n=$notice;window='W1';atIssue=$true}
    @{src='S';seq=2;event='issue';id=$issue;p=$parent;c=$child;range='[0,4096)'}
    @{src='S';seq=3;event='producer';id=$issue}
    @{src='L';seq=1;event='lowerTerminal';n=$notice;status='ok';bytes=4096}
    @{src='N';seq=1;event='packet';n=$notice;status='ok';bytes=4096}
    @{src='C';seq=1;event='processed';id=$issue;c=$child}
    @{src='Q';seq=1;event='privateRelease';slot=$slot;id=$issue}
    @{src='P';seq=1;event='decision';p=$parent;children=@($child);status='ok';bytes=4096}
    @{src='P';seq=2;event='returned';p=$parent;status='ok';bytes=4096}
    @{src='R';seq=1;event='accepted';p=$parent;status='ok';bytes=4096}
    @{src='P';seq=3;event='retired';p=$parent}
)
function Test-Source202($rows,$src,$last){
    $nums=@($rows|Where-Object src -eq $src|ForEach-Object {$_.seq})
    return (($nums -join ',') -ceq ((1..$last) -join ','))
}
$cases=[ordered]@{complete='';no_binding='binding';no_child_terminal='lowerTerminal';no_parent_return='returned'}
foreach($case in $cases.Keys){
    $rows=@($trace|Where-Object {$_.event -cne $cases[$case]})
    $e=@{}
    foreach($r in $rows){if($e.ContainsKey($r.event)){throw 'duplicate'};$e[$r.event]=$r}
    $sent=(Test-Source202 $rows 'S' 3) -and $e.issue.id -ceq $e.reserve.id -and $e.issue.p -ceq $parent -and $e.issue.c -ceq $child -and $e.issue.range -ceq $e.reserve.range
    $packet=(Test-Source202 $rows 'N' 1) -and $e.packet.n -ceq $notice
    $closed=$seal.closed -and $seal.window -ceq $header.window -and ($seal.carryIn+$seal.carryOut+$seal.late) -eq 0 -and $sent -and $packet -and $seal.issues[0] -ceq $e.issue.id -and $seal.notices[0] -ceq $e.packet.n
    $bij=$seal.perIssue -eq 1 -and ($seal.split+$seal.cancel+$seal.retry) -eq 0
    $direct=$sent -and $packet -and (Test-Source202 $rows 'B' 1) -and $e.binding.atIssue -and $e.binding.window -ceq $header.window -and $e.binding.id -ceq $e.issue.id -and $e.binding.n -ceq $e.packet.n
    # 201: report possible inference separately. It never invents a binding row.
    $inferOnly=!$direct -and $closed -and $bij -and $seal.issues.Count -eq 1 -and $seal.notices.Count -eq 1
    $terminal=(Test-Source202 $rows 'L' 1) -and $e.lowerTerminal.n -ceq $e.packet.n -and $e.lowerTerminal.status -ceq $e.packet.status -and $e.lowerTerminal.bytes -eq $e.packet.bytes
    $childOK=$direct -and $terminal -and $e.processed.id -ceq $e.issue.id -and $e.processed.c -ceq $child -and $e.producer.id -ceq $e.issue.id
    $slotOK=$childOK -and $e.privateRelease.id -ceq $e.issue.id -and $e.privateRelease.slot -ceq $e.reserve.slot
    $parentOK=(Test-Source202 $rows 'P' 3) -and (Test-Source202 $rows 'R' 1) -and $e.decision.children.Count -eq 1 -and $e.decision.children[0] -ceq $child -and $e.retired.p -ceq $parent
    foreach($name in 'decision','returned','accepted'){
        $parentOK=$parentOK -and $e[$name].p -ceq $parent -and $e[$name].status -ceq 'ok' -and $e[$name].bytes -eq 4096
    }
    $actual=@($direct,$inferOnly,$terminal,$childOK,$slotOK,$parentOK)|ForEach-Object {[int]$_}
    $expected=@{complete='101111';no_binding='011001';no_child_terminal='100001';no_parent_return='101110'}
    if(!$sent -or !$packet -or !$closed -or !$bij -or ($actual -join '') -cne $expected[$case]){throw "$case $actual"}
    [pscustomobject]@{case=$case;direct=$direct;inference_only=$inferOnly;terminal_by_notice=$terminal;child_confirmed=$childOK;private_release_supported=$slotOK;parent_return_confirmed=$parentOK}
}
