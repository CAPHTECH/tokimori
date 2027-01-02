// The Quint source read by examples/quint.rs, tests/quint.rs and tools/check_quint.py.
// Check it with `quint typecheck examples/quint/delivery.qnt`.

/// An order is delivered, or it is retried. `retry` and `resume` can alternate forever.
module delivery {
  /// Retries are counted up to this number.
  pure val MAX_LOGGED = 1

  /// "Pending", "Retrying" or "Delivered".
  var phase: str
  var logged: int

  val pending = phase == "Pending"
  val delivered = phase == "Delivered"
  val neverRetried: bool = logged == 0

  action init = all {
    phase' = "Pending",
    logged' = 0,
  }

  action complete = all {
    phase == "Pending",
    phase' = "Delivered",
    logged' = logged,
  }

  action retry = all {
    phase == "Pending",
    phase' = "Retrying",
    logged' = if (logged < MAX_LOGGED) logged + 1 else logged,
  }

  action resume = all {
    phase == "Retrying",
    phase' = "Pending",
    logged' = logged,
  }

  action step = any {
    complete,
    retry,
    resume,
  }

  invariant loggedInRange = 0 <= logged and logged <= MAX_LOGGED

  observation retrying = phase == "Retrying"

  temporal completeStrong = strongFair(complete, (phase, logged))
  temporal completeWeak = weakFair(complete, (phase, logged))
  temporal resumeWeak = weakFair(resume, (phase, logged))

  temporal deliveredWhenStrong =
    completeStrong and resumeWeak implies eventually(delivered)
  temporal deliveredWhenWeak =
    completeWeak and resumeWeak implies eventually(delivered)
  temporal pendingIsDelivered =
    completeStrong and resumeWeak implies always(pending implies eventually(delivered))
  temporal staysDelivered =
    completeStrong and resumeWeak implies always(eventually(delivered))
  // Without `resumeWeak`, the delivery can stay at "Retrying" forever.
  temporal deliveredWithoutResume = completeStrong implies eventually(delivered)

  run completesTest = init.then(complete).expect(delivered)
}
