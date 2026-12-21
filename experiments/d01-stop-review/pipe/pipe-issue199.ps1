# Synthetic only. Issuer is a stable logical name, not a process lifetime.
# Both commands have been issued before either packet arrives. Even a
# completed new issue stays in the candidate universe until the cut closes.
$ErrorActionPreference='Stop'
function Resolve-PipeIssue199($Packets,$Producers,$Fields,$Complete){
    if(!$Complete -or $Packets.Count -ne 2 -or $Producers.Count -ne 2){return 'hold'}
    $keys=@()
    foreach($e in ($Packets+$Producers)){
        $parts=@()
        foreach($f in $Fields){
            if($null -eq $e[$f] -or [string]$e[$f] -cnotmatch '^[0-9]+$'){return 'hold'}
            $parts+=$e[$f]
        }
        $keys+=($parts -join '/')
    }
    if($keys[0] -ceq $keys[1] -or $keys[2] -ceq $keys[3]){return 'hold'}
    if($keys[0] -ceq $keys[2] -and $keys[1] -ceq $keys[3]){return '01'}
    if($keys[0] -ceq $keys[3] -and $keys[1] -ceq $keys[2]){return '10'}
    return 'hold'
}
$rows=foreach($scenario in 'same_run','reset','reset_run_reused'){
    $old=@{request=9;generation=8;issuer=4;issue=1;run=31}
    $new=$old.Clone()
    if($scenario -eq 'same_run'){$new.issue=2}
    if($scenario -eq 'reset'){$new.run=32}
    foreach($schema in 'issue','run_issue'){
        $fields=@('request','generation','issuer','issue')
        if($schema -eq 'run_issue'){$fields+='run'}
        # o/n old/new packet, O/N old/new producer. Arrival order is not an input key.
        foreach($order in 'ONon','ONno','OnNo','noNO'){
            $pk=@();$pr=@()
            foreach($ev in $order.ToCharArray()){
                switch -CaseSensitive ([string]$ev) {
                    'o' {$pk+=$old.Clone()}
                    'n' {$pk+=$new.Clone()}
                    'O' {$pr+=$old.Clone()}
                    'N' {$pr+=$new.Clone()}
                }
            }
            $oracle=if(($order.IndexOf('o') -lt $order.IndexOf('n')) -eq ($order.IndexOf('O') -lt $order.IndexOf('N'))){'01'}else{'10'}
            foreach($gap in 'none','packet_issue','producer_issue','missing_packet','missing_producer','incomplete','duplicate'){
                $a=@($pk[0].Clone(),$pk[1].Clone());$b=@($pr[0].Clone(),$pr[1].Clone())
                switch($gap){
                    'packet_issue' {$a[0].issue=$null}
                    'producer_issue' {$b[1].issue=$null}
                    'missing_packet' {$a=@($a[0])}
                    'missing_producer' {$b=@($b[1])}
                    'duplicate' {$a+=$a[0]}
                }
                $actual=Resolve-PipeIssue199 $a $b $fields ($gap -ne 'incomplete')
                $unique=$scenario -eq 'same_run' -or ($scenario -eq 'reset' -and $schema -eq 'run_issue')
                $expected=if($gap -eq 'none' -and $unique){$oracle}else{'hold'}
                if($actual -cne $expected){throw "$scenario $schema $order $gap $actual/$expected"}
                [pscustomobject]@{scenario=$scenario;schema=$schema;order=$order;gap=$gap;pair=$actual}
            }
            if($schema -eq 'run_issue'){
                foreach($side in 'packet_run','producer_run'){
                    $a=@($pk[0].Clone(),$pk[1].Clone());$b=@($pr[0].Clone(),$pr[1].Clone())
                    if($side -eq 'packet_run'){$a[1].run=$null}else{$b[0].run=$null}
                    $actual=Resolve-PipeIssue199 $a $b $fields $true
                    if($actual -cne 'hold'){throw $side}
                    [pscustomobject]@{scenario=$scenario;schema=$schema;order=$order;gap=$side;pair=$actual}
                }
            }
        }
    }
}
if($rows.Count -ne 192){throw "coverage $($rows.Count)"}
$rows
