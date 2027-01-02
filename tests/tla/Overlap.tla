------------------------------ MODULE Overlap ------------------------------
EXTENDS Naturals
VARIABLE place
vars == <<place>>
Init == place = 0
Try == place = 0 /\ place' \in {1, 2}
Slip == place = 0 /\ place' = 1
Back == place = 1 /\ place' = 0
Next == Try \/ Slip \/ Back
Spec == Init /\ [][Next]_vars /\ WF_vars(Back) /\ SF_vars(Try)
Arrived == place = 2
Arrives == <>Arrived
=============================================================================
