use soroban_sdk::contracterror;

/// Every error the contract can return. The number is what clients see.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    // Setup and configuration
    InvalidThresholds = 1,
    DuplicateSigner = 2,
    SignerNotFound = 3,
    WouldBreakThresholds = 4,
    InvalidPolicy = 5,

    // Authorization (`__check_auth`)
    NoSignatures = 10,
    SignaturesNotSorted = 11,
    UnknownSigner = 12,
    NotEnoughOperatorSignatures = 13,
    NotEnoughAdminSignatures = 14,
    ExternalCallDenied = 15,
    UnknownFunction = 16,

    // Payouts and book transfers
    Paused = 20,
    NotPaused = 21,
    InvalidAmount = 22,
    TokenNotEnabled = 23,
    AboveMaxPerPayout = 24,
    DailyLimitExceeded = 25,
    MustQueue = 26,
    PayoutNotFound = 27,
    NotYetReleasable = 28,
    SameSubAccount = 29,
}
