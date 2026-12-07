# Security policy

This contract holds customer funds on behalf of a custodian, so please report vulnerabilities privately.

## Reporting

Use GitHub's private vulnerability reporting on this repository (Security tab, "Report a vulnerability"). Include:

- what is affected (function, rule, or deployment);
- steps or a failing test that shows it;
- what an attacker needs: which keys, which role, or nothing.

Please don't open a public issue or pull request for a vulnerability, and don't test against a deployment you don't operate.

## Scope

In scope: the contract in `contracts/omnibus`, its authorization (`__check_auth`), limits, timelock, pause, upgrade path, and the deploy and verification scripts.

Out of scope: the Stellar protocol and the Soroban host, token contracts other than how this contract calls them, and key management at whoever deploys it. [docs/threat-model.md](docs/threat-model.md) lists what the contract does and does not defend against.

## Status

This code has not been audited. The testnet deployment in [deployments/testnet.json](deployments/testnet.json) is for development. Do not use it with real funds without an independent audit.
