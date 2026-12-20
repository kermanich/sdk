# sdk, build 3: thousands of types as data

Status: built in the night of 2026-12-20, without an AWS account. Deviations are in section 8.

Importer, data list and the simulated Cloud Control live in the [`aws`](https://github.com/kermanich/aws) repository, because they are about AWS only.

## 1. Scope

**In:** loading types at run time, import of CloudFormation schemas, adoption and drift messages, account limits, credentials for one call, the list of types that hold data.
**Out:** Azure and Google models, WebAssembly hooks (they come with the first type that cannot be handled inside the engine), Terraform provider conversion.

## 2. Types loaded as data

- A **type package** is one file: definitions in compact form, interned names, sorted by type, with an index. The core maps it into memory and reads only what is used. The prototype needed 6.5 MiB for 1,957 types.
- Identity: `<publisher>/<type>@<version>` plus the hash of the package. The root configuration pins the hash.
- A new package is planned like any change: which existing objects get other rules, and which fields disappear.

**From a CloudFormation schema to our rules**

| Schema | Rule |
|---|---|
| `createOnlyProperties` | `onChange: replace`, marked "cloud model, unverified" |
| `conditionalCreateOnlyProperties` | `onChange: tryInPlace` |
| `writeOnlyProperties` | `readable: false` |
| `readOnlyProperties` | status |
| `propertyTransform` | compare after the transformation, if it is one we can compute. Otherwise "may be rewritten by the cloud" |
| no update handler | every change is `replace` |
| `tagging` | where the owner mark goes |
| the data list | `holdsData`, `loses` |

A property that the importer does not understand makes the type "read only", and it is listed. Nothing is guessed silently.

## 3. New messages

- `Manifest.maturity` per type: `generic` or `verified`, shown on plan lines.
- `AdoptRequest` and `AdoptResult`: an outside object becomes a spec, with everything that cannot be read marked `cannot be checked`, and everything equal to the default left out.
- `Drift`: path, wanted, found, since when, who changed it if known.
- `Budget{account, region, api, calls}`: engines ask before calling. One owner per account in the core.
- `Credential`: short-lived, for one call or 15 minutes, passed in the request and never stored.

## 4. The list of types that hold data

`data-types.yaml`: type, `yes`, `no` or `unsure`, reason, who reviewed it, date. Start: 104 yes and 99 unsure from the prototype. **`unsure` and missing both count as yes.** The release check fails when a new type has no entry.

**A person must review this list before build 3 writes to AWS.**

## 5. Simulator and conformance

- `simcloud` gets a Cloud Control mode: request tokens, one operation per object at a time, progress that has to be asked for, partial failure, tokens that expire.
- New conformance cases: adoption writes nothing; import, format and sync back plans nothing; a rewritten value is not drift.

## 6. Prior art to read before coding

`cfn-schemas` and the prototype's `types.rs`; `tf-awscc` for suppressed types and why; OpenTofu `1e91994`, `internal/plans/objchange/normalize_obj.go`, for values that are equal but written differently. Record file and commit here.

## 7. Done when

All usable types load in under 1 s and under 20 MiB, and the replacement rules agree with the prototype's comparison (91% with the Terraform provider) or better.

**Order:** hours 0–2, then frozen. **Cut first:** who changed it. **Never cut:** `unsure` counts as yes. Size: 2,500–3,500 lines *(estimate)*.

## 8. As built

| Spec | Built |
|---|---|
| package is mapped into memory | read into memory: 2.7 MiB for 1,957 types, open in 6.3 ms. Mapping would save nothing |
| a new package is planned like a change | **missing.** The hash is pinned; which objects get other rules is not shown |
| `Budget` | the engine asks before every call over a socket of the core |
| `Drift` with who changed it | path, wanted, found, since when. Who changed it was cut |
| maturity `generic`, `verified` | also `simulated`: in depth, but only tested against a simulation |
| `simcloud` with a Cloud Control mode | a simulated AWS of its own in `aws/crates/sim`, as an HTTP server |
| agreement of the replacement rules: 91% | 90.7% with the Terraform provider. The rest is unexplained: no list of reasons for each difference |
| 104 yes, 99 unsure | 122 yes, 228 unsure, 1,607 no. **No person has reviewed the list** |

New in the conformance kit: adoption writes nothing, an adopted object is not drift, every call is turned away once with "slower", and after every interruption the result is compared with what the plan promised.

**Prior art read:** the prototype's `types.rs`; `tf-awscc` `4578184e`, `internal/provider/all_schemas.hcl`, for suppressed types (what came of it is in `aws/spec3.md`, section 11); `tf-aws` `2e4ba701` through the list of facts that the prototype extracted. Reading only, nothing ported. `normalize_obj.go` of OpenTofu was not read.
