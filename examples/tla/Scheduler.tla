----------------------------- MODULE Scheduler -----------------------------
\* A scheduler runs a batch of jobs on a resource that others also occupy.
EXTENDS Naturals

CONSTANT Jobs

VARIABLES pending, busy

vars == <<pending, busy>>

Init ==
    /\ pending = Jobs
    /\ busy = FALSE

Occupy ==
    /\ pending > 0
    /\ ~busy
    /\ busy' = TRUE
    /\ UNCHANGED pending

Release ==
    /\ busy
    /\ busy' = FALSE
    /\ UNCHANGED pending

Run ==
    /\ pending > 0
    /\ ~busy
    /\ pending' = pending - 1
    /\ UNCHANGED busy

Next == Occupy \/ Release \/ Run

-----------------------------------------------------------------------------
\* The same steps under three sets of assumptions.

Spec == Init /\ [][Next]_vars

WeakSpec ==
    /\ Init
    /\ [][Next]_vars
    /\ WF_vars(Release)
    /\ WF_vars(Run)

StrongSpec ==
    /\ Init
    /\ [][Next]_vars
    /\ WF_vars(Release)
    /\ SF_vars(Run)

-----------------------------------------------------------------------------
WithinBatch == pending \in 0..Jobs
Unfinished == pending > 0
Finished == pending = 0
Occupied == busy
Free == ~busy

Completes == <>Finished
Recovers == Occupied ~> Free
=============================================================================
