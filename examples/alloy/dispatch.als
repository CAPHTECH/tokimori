module dispatch

// Workers take jobs and deliver them. Taking a job does not look at the other workers.
// A delivered job can come back to a worker.
sig Job {}
sig Worker { var job: lone Job }
var sig Done in Job {}

pred Exclusive { all j: Job | lone job.j }
pred Taken { some job }
pred Delivered { some Done }
pred Idle { no job }

pred take[w: Worker, j: Job] {
  no w.job
  j not in Done
  job' = job + w -> j
  Done' = Done
}
// Delivering a job releases every worker that holds it.
pred finish[w: Worker] {
  some w.job
  job' = job - (Worker -> w.job)
  Done' = Done + w.job
}
pred recall[w: Worker, j: Job] {
  no w.job
  j in Done
  job' = job + w -> j
  Done' = Done - j
}
pred wait {
  job' = job
  Done' = Done
}

fact Start { no job and no Done }
fact Steps {
  always (wait or (some w: Worker | finish[w] or some j: Job | take[w, j] or recall[w, j]))
}

assert OneHolder { always Exclusive }
assert TakenIsDelivered { always (Taken implies eventually Delivered) }

alone: check OneHolder for exactly 1 Job, exactly 1 Worker, 5 steps
aloneModels: run {} for exactly 1 Job, exactly 1 Worker, 5 steps
pair: check OneHolder for exactly 1 Job, exactly 2 Worker, 5 steps
pairModels: run {} for exactly 1 Job, exactly 2 Worker, 5 steps
short: check OneHolder for exactly 1 Job, exactly 2 Worker, 2 steps
shortModels: run {} for exactly 1 Job, exactly 2 Worker, 2 steps

check TakenIsDelivered for exactly 1 Job, exactly 1 Worker, 5 steps

delivery: run { eventually Delivered } for exactly 1 Job, exactly 1 Worker, 5 steps
recurring: run { always eventually Taken and always eventually Delivered }
  for exactly 1 Job, exactly 1 Worker, 5 steps
// The Rust model can name either worker for the delivery in this trace.
handover: run { eventually (not Exclusive and after Delivered) }
  for exactly 1 Job, exactly 2 Worker, 5 steps
