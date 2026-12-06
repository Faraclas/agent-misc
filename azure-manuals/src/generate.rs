//! Hand-authored contract generator for Azure Resource Manager (`azure_core`) and Azure AI Foundry / OpenAI (`azure_ai`).
//!
//! Emits deterministic UTCP 1.0 HTTP manuals against `https://management.azure.com` authenticated with
//! `Authorization: Bearer ${AZURE_TOKEN}` (`https://management.azure.com/.default`).
//!
//! Security boundary: `listKeys` endpoints (Key Vault secrets, Storage account keys, Cognitive Services API keys),
//! IAM role-assignment mutations, and destructive subscription/resource-group/account deletions are excluded by design.

use indexmap::IndexMap;
use serde_json::{json, Map, Value};

pub const BASE_URL: &str = "https://management.azure.com";
pub const AZURE_TOKEN_VAR: &str = "AZURE_TOKEN";
pub const AZURE_SCOPE: &str = "https://management.azure.com/.default";

pub const AZURE_CORE_MANUAL: &str = "azure_core";
pub const AZURE_CORE_HINT: &str = "Azure subscriptions, resource groups, VMs, vaults, cost";

pub const AZURE_AI_MANUAL: &str = "azure_ai";
pub const AZURE_AI_HINT: &str = "Azure AI Foundry and OpenAI accounts, models, deployments";

pub const UNTESTED: &str = "(untested)";
pub const DELETE_NOTE: &str = "Delete only what the user asked for or what you created.";

/// Write operations verified end-to-end against live disposable Azure fixtures.
pub const TESTED_WRITES: &[(&str, &str)] = &[];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManualSpec {
    pub name: &'static str,
    pub hint: &'static str,
    pub description: &'static str,
}

pub const MANUALS: &[ManualSpec] = &[
    ManualSpec {
        name: AZURE_CORE_MANUAL,
        hint: AZURE_CORE_HINT,
        description: "Azure Resource Manager subscriptions, resource groups, resources, Key Vault metadata, Storage metadata, virtual machines, Monitor metrics, and Cost Management queries.",
    },
    ManualSpec {
        name: AZURE_AI_MANUAL,
        hint: AZURE_AI_HINT,
        description: "Azure AI Foundry, Azure OpenAI, and Cognitive Services accounts, regional model catalogs, TPM/PTU capacities, quota usages, model deployments, and RAI policies.",
    },
];

pub struct Generated {
    pub manuals: IndexMap<&'static str, Value>,
    pub report: Value,
    pub scopes_markdown: String,
}

struct ToolDef {
    manual: &'static str,
    name: &'static str,
    method: &'static str,
    path_and_query: &'static str,
    is_write: bool,
    summary: &'static str,
    tags: &'static [&'static str],
    inputs: Value,
    outputs: Value,
    body_field: Option<&'static str>,
}

fn arm_list_output(item_properties: Value) -> Value {
    json!({
        "type": "object",
        "properties": {
            "value": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": item_properties
                }
            },
            "nextLink": {
                "type": "string",
                "description": "Continuation URL when additional pages exist."
            }
        }
    })
}

fn arm_resource_output(extra_properties: Value) -> Value {
    let mut props = Map::new();
    props.insert("id".into(), json!({ "type": "string" }));
    props.insert("name".into(), json!({ "type": "string" }));
    props.insert("type".into(), json!({ "type": "string" }));
    props.insert("location".into(), json!({ "type": "string" }));
    props.insert("tags".into(), json!({ "type": "object" }));
    if let Some(obj) = extra_properties.as_object() {
        for (k, v) in obj {
            props.insert(k.clone(), v.clone());
        }
    }
    json!({
        "type": "object",
        "properties": Value::Object(props)
    })
}

fn sub_prop() -> Value {
    json!({
        "type": "string",
        "description": "Target Azure subscription ID (UUID)."
    })
}

fn rg_prop() -> Value {
    json!({
        "type": "string",
        "description": "Target Azure resource group name."
    })
}

fn ai_account_prop() -> Value {
    json!({
        "type": "string",
        "description": "Azure AI Foundry, Azure OpenAI, or Cognitive Services account name."
    })
}

fn build_ai_tools() -> Vec<ToolDef> {
    let account_item_props = json!({
        "id": { "type": "string" },
        "name": { "type": "string" },
        "kind": { "type": "string", "description": "Account kind, e.g. 'AIServices' or 'OpenAI'." },
        "location": { "type": "string" },
        "sku": { "type": "object", "properties": { "name": { "type": "string" } } },
        "properties": {
            "type": "object",
            "properties": {
                "endpoint": { "type": "string" },
                "customSubDomainName": { "type": "string" },
                "provisioningState": { "type": "string" },
                "publicNetworkAccess": { "type": "string" }
            }
        }
    });

    let deployment_item_props = json!({
        "id": { "type": "string" },
        "name": { "type": "string" },
        "sku": {
            "type": "object",
            "properties": {
                "name": { "type": "string" },
                "capacity": { "type": "integer", "description": "Provisioned capacity (TPM in thousands, or PTU units)." }
            }
        },
        "properties": {
            "type": "object",
            "properties": {
                "provisioningState": { "type": "string" },
                "raiPolicyName": { "type": "string" },
                "versionUpgradeOption": { "type": "string" },
                "model": {
                    "type": "object",
                    "properties": {
                        "format": { "type": "string" },
                        "name": { "type": "string" },
                        "version": { "type": "string" }
                    }
                }
            }
        }
    });

    vec![
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "list_ai_accounts",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/providers/Microsoft.CognitiveServices/accounts?api-version=2024-10-01",
            is_write: false,
            summary: "List Azure AI Foundry, Azure OpenAI, and Cognitive Services accounts across a subscription (if RBAC is scoped to a single resource rather than the subscription, use azure_core.list_resources).",
            tags: &["azure", "ai", "foundry", "openai", "cognitive-services", "accounts", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop()
                },
                "required": ["subscriptionId"]
            }),
            outputs: arm_list_output(account_item_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "list_rg_ai_accounts",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts?api-version=2024-10-01",
            is_write: false,
            summary: "List Azure AI Foundry and Azure OpenAI accounts in a resource group.",
            tags: &["azure", "ai", "foundry", "openai", "cognitive-services", "accounts", "resource-group", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop()
                },
                "required": ["subscriptionId", "resourceGroupName"]
            }),
            outputs: arm_list_output(account_item_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "get_ai_account",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}?api-version=2024-10-01",
            is_write: false,
            summary: "Get endpoint URL, kind (AIServices or OpenAI), SKU, location, and properties of an Azure AI account.",
            tags: &["azure", "ai", "foundry", "openai", "cognitive-services", "account", "endpoint"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "accountName": ai_account_prop()
                },
                "required": ["subscriptionId", "resourceGroupName", "accountName"]
            }),
            outputs: arm_resource_output(account_item_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "create_or_update_ai_account",
            method: "PUT",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}?api-version=2024-10-01",
            is_write: true,
            summary: "Create or update an Azure AI Foundry or Azure OpenAI account.",
            tags: &["azure", "ai", "foundry", "openai", "cognitive-services", "account", "create", "update"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "accountName": ai_account_prop(),
                    "kind": {
                        "type": "string",
                        "description": "Account kind, e.g. 'AIServices' (Azure AI Foundry) or 'OpenAI' (Azure OpenAI)."
                    },
                    "location": {
                        "type": "string",
                        "description": "Azure region name, e.g. 'eastus2' or 'swedencentral'."
                    },
                    "sku": {
                        "type": "object",
                        "description": "Pricing tier SKU, typically {\"name\": \"S0\"}.",
                        "properties": {
                            "name": {
                                "type": "string",
                                "description": "SKU name, e.g. 'S0'."
                            },
                            "tier": {
                                "type": "string",
                                "description": "Optional SKU tier."
                            }
                        },
                        "required": ["name"]
                    },
                    "properties": {
                        "type": "object",
                        "description": "Optional account properties such as customSubDomainName, publicNetworkAccess, and disableLocalAuth.",
                        "properties": {
                            "customSubDomainName": {
                                "type": "string",
                                "description": "Custom subdomain required for Entra ID bearer auth and OpenAI endpoints."
                            },
                            "publicNetworkAccess": {
                                "type": "string",
                                "description": "'Enabled' or 'Disabled'."
                            },
                            "disableLocalAuth": {
                                "type": "boolean",
                                "description": "Set true to enforce Entra ID token authentication and disable static API keys."
                            }
                        }
                    },
                    "tags": {
                        "type": "object",
                        "description": "Optional resource tags (key/value string pairs).",
                        "additionalProperties": { "type": "string" }
                    }
                },
                "required": ["subscriptionId", "resourceGroupName", "accountName", "kind", "location", "sku"]
            }),
            outputs: arm_resource_output(account_item_props),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "list_location_models",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/providers/Microsoft.CognitiveServices/locations/{location}/models?api-version=2024-10-01",
            is_write: false,
            summary: "List foundation models (GPT, o-series, embeddings, MaaS) available to deploy in an Azure region (location, e.g. eastus2 or swedencentral).",
            tags: &["azure", "ai", "foundry", "openai", "models", "catalog", "location", "region", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "location": {
                        "type": "string",
                        "description": "Azure region name, e.g. 'eastus2' or 'swedencentral'."
                    }
                },
                "required": ["subscriptionId", "location"]
            }),
            outputs: arm_list_output(json!({
                "kind": { "type": "string" },
                "skuName": { "type": "string" },
                "model": {
                    "type": "object",
                    "properties": {
                        "format": { "type": "string" },
                        "name": { "type": "string" },
                        "version": { "type": "string" },
                        "lifecycleStatus": { "type": "string" },
                        "capabilities": { "type": "object" },
                        "skus": { "type": "array", "items": { "type": "object" } }
                    }
                }
            })),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "list_model_capacities",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/providers/Microsoft.CognitiveServices/modelCapacities?api-version=2024-10-01",
            is_write: false,
            summary: "Check available TPM and PTU deployment capacity across Azure regions for a model.",
            tags: &["azure", "ai", "foundry", "openai", "capacity", "tpm", "ptu", "quota", "region", "models"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "modelFormat": {
                        "type": "string",
                        "description": "Optional model format filter, e.g. 'OpenAI'."
                    },
                    "modelName": {
                        "type": "string",
                        "description": "Optional model name filter, e.g. 'gpt-4o' or 'o3-mini'."
                    },
                    "modelVersion": {
                        "type": "string",
                        "description": "Optional model version filter, e.g. '2024-11-20'."
                    }
                },
                "required": ["subscriptionId"]
            }),
            outputs: arm_list_output(json!({
                "location": { "type": "string" },
                "properties": {
                    "type": "object",
                    "properties": {
                        "model": { "type": "object" },
                        "skuName": { "type": "string" },
                        "availableCapacity": { "type": "number" },
                        "availableFinetuneCapacity": { "type": "number" }
                    }
                }
            })),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "list_location_usages",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/providers/Microsoft.CognitiveServices/locations/{location}/usages?api-version=2024-10-01",
            is_write: false,
            summary: "Get current TPM quota usage versus regional limits for Azure AI and OpenAI in an Azure region.",
            tags: &["azure", "ai", "foundry", "openai", "quota", "usages", "tpm", "limits", "region", "location"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "location": {
                        "type": "string",
                        "description": "Azure region name, e.g. 'eastus2' or 'swedencentral'."
                    }
                },
                "required": ["subscriptionId", "location"]
            }),
            outputs: arm_list_output(json!({
                "unit": { "type": "string" },
                "name": {
                    "type": "object",
                    "properties": {
                        "value": { "type": "string" },
                        "localizedValue": { "type": "string" }
                    }
                },
                "currentValue": { "type": "number" },
                "limit": { "type": "number" },
                "quotaPeriod": { "type": "string" }
            })),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "list_deployments",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}/deployments?api-version=2024-10-01",
            is_write: false,
            summary: "List provisioned model deployments (model name, version, SKU, TPM capacity, provisioningState) on an Azure AI or OpenAI account.",
            tags: &["azure", "ai", "foundry", "openai", "deployments", "models", "tpm", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "accountName": ai_account_prop()
                },
                "required": ["subscriptionId", "resourceGroupName", "accountName"]
            }),
            outputs: arm_list_output(deployment_item_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "get_deployment",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}/deployments/{deploymentName}?api-version=2024-10-01",
            is_write: false,
            summary: "Get details of a specific model deployment on an Azure AI or OpenAI account.",
            tags: &["azure", "ai", "foundry", "openai", "deployment", "model", "tpm"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "accountName": ai_account_prop(),
                    "deploymentName": {
                        "type": "string",
                        "description": "Model deployment name on the account."
                    }
                },
                "required": ["subscriptionId", "resourceGroupName", "accountName", "deploymentName"]
            }),
            outputs: arm_resource_output(deployment_item_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "create_or_update_deployment",
            method: "PUT",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}/deployments/{deploymentName}?api-version=2024-10-01",
            is_write: true,
            summary: "Provision a new model deployment or update TPM capacity and version on an Azure AI Foundry or Azure OpenAI account.",
            tags: &["azure", "ai", "foundry", "openai", "deployment", "provision", "deploy", "model", "tpm", "create", "update"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "accountName": ai_account_prop(),
                    "deploymentName": {
                        "type": "string",
                        "description": "Name of the model deployment to create or update."
                    },
                    "sku": {
                        "type": "object",
                        "description": "Deployment SKU and capacity, e.g. {\"name\": \"GlobalStandard\", \"capacity\": 50} (TPM in thousands).",
                        "properties": {
                            "name": {
                                "type": "string",
                                "description": "Deployment SKU name, e.g. 'GlobalStandard', 'Standard', or 'DataZoneStandard'."
                            },
                            "capacity": {
                                "type": "integer",
                                "description": "Capacity in thousands of tokens per minute (TPM) or PTU units."
                            }
                        },
                        "required": ["name"]
                    },
                    "properties": {
                        "type": "object",
                        "description": "Model selection and optional Responsible AI policy settings.",
                        "properties": {
                            "model": {
                                "type": "object",
                                "description": "Foundation model identifier, e.g. {\"format\": \"OpenAI\", \"name\": \"gpt-4o\", \"version\": \"2024-11-20\"}.",
                                "properties": {
                                    "format": {
                                        "type": "string",
                                        "description": "Model provider format, e.g. 'OpenAI'."
                                    },
                                    "name": {
                                        "type": "string",
                                        "description": "Model name, e.g. 'gpt-4o', 'o3-mini', or 'text-embedding-3-large'."
                                    },
                                    "version": {
                                        "type": "string",
                                        "description": "Model version string, e.g. '2024-11-20'."
                                    }
                                },
                                "required": ["format", "name"]
                            },
                            "raiPolicyName": {
                                "type": "string",
                                "description": "Optional Responsible AI policy name (e.g. 'Microsoft.DefaultV2')."
                            },
                            "versionUpgradeOption": {
                                "type": "string",
                                "description": "Optional auto-upgrade policy, e.g. 'OnceNewDefaultVersionAvailable' or 'NoAutoUpgrade'."
                            }
                        },
                        "required": ["model"]
                    }
                },
                "required": ["subscriptionId", "resourceGroupName", "accountName", "deploymentName", "sku", "properties"]
            }),
            outputs: arm_resource_output(deployment_item_props),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "delete_deployment",
            method: "DELETE",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}/deployments/{deploymentName}?api-version=2024-10-01",
            is_write: true,
            summary: "Delete a model deployment from an Azure AI or OpenAI account and release its TPM quota.",
            tags: &["azure", "ai", "foundry", "openai", "deployment", "delete", "quota", "tpm"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "accountName": ai_account_prop(),
                    "deploymentName": {
                        "type": "string",
                        "description": "Name of the model deployment to delete."
                    }
                },
                "required": ["subscriptionId", "resourceGroupName", "accountName", "deploymentName"]
            }),
            outputs: json!({
                "type": "object",
                "description": "Empty object on HTTP 200/202/204 deletion completion."
            }),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "list_account_models",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}/models?api-version=2024-10-01",
            is_write: false,
            summary: "List models eligible for deployment on a specific Azure AI or OpenAI account.",
            tags: &["azure", "ai", "foundry", "openai", "models", "account", "eligible", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "accountName": ai_account_prop()
                },
                "required": ["subscriptionId", "resourceGroupName", "accountName"]
            }),
            outputs: arm_list_output(json!({
                "format": { "type": "string" },
                "name": { "type": "string" },
                "version": { "type": "string" },
                "lifecycleStatus": { "type": "string" },
                "skus": { "type": "array", "items": { "type": "object" } },
                "capabilities": { "type": "object" }
            })),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_AI_MANUAL,
            name: "list_rai_policies",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}/raiPolicies?api-version=2024-10-01",
            is_write: false,
            summary: "List Responsible AI content-filtering policies on an Azure AI or OpenAI account.",
            tags: &["azure", "ai", "foundry", "openai", "rai", "content-filter", "safety", "policies", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "accountName": ai_account_prop()
                },
                "required": ["subscriptionId", "resourceGroupName", "accountName"]
            }),
            outputs: arm_list_output(json!({
                "id": { "type": "string" },
                "name": { "type": "string" },
                "properties": {
                    "type": "object",
                    "properties": {
                        "basePolicyName": { "type": "string" },
                        "mode": { "type": "string" },
                        "contentFilters": { "type": "array", "items": { "type": "object" } }
                    }
                }
            })),
            body_field: None,
        },
    ]
}

fn build_core_tools() -> Vec<ToolDef> {
    let rg_item_props = json!({
        "id": { "type": "string" },
        "name": { "type": "string" },
        "location": { "type": "string" },
        "tags": { "type": "object" },
        "properties": {
            "type": "object",
            "properties": {
                "provisioningState": { "type": "string" }
            }
        }
    });

    let generic_resource_props = json!({
        "id": { "type": "string" },
        "name": { "type": "string" },
        "type": { "type": "string" },
        "kind": { "type": "string" },
        "location": { "type": "string" },
        "sku": { "type": "object" },
        "tags": { "type": "object" },
        "provisioningState": { "type": "string" }
    });

    let vault_props = json!({
        "id": { "type": "string" },
        "name": { "type": "string" },
        "location": { "type": "string" },
        "tags": { "type": "object" },
        "properties": {
            "type": "object",
            "properties": {
                "vaultUri": { "type": "string" },
                "tenantId": { "type": "string" },
                "sku": { "type": "object" },
                "enableRbacAuthorization": { "type": "boolean" },
                "enableSoftDelete": { "type": "boolean" },
                "publicNetworkAccess": { "type": "string" }
            }
        }
    });

    let storage_props = json!({
        "id": { "type": "string" },
        "name": { "type": "string" },
        "kind": { "type": "string" },
        "location": { "type": "string" },
        "sku": { "type": "object" },
        "properties": {
            "type": "object",
            "properties": {
                "provisioningState": { "type": "string" },
                "primaryEndpoints": { "type": "object" },
                "allowBlobPublicAccess": { "type": "boolean" },
                "minimumTlsVersion": { "type": "string" }
            }
        }
    });

    let vm_props = json!({
        "id": { "type": "string" },
        "name": { "type": "string" },
        "location": { "type": "string" },
        "zones": { "type": "array", "items": { "type": "string" } },
        "properties": {
            "type": "object",
            "properties": {
                "vmId": { "type": "string" },
                "provisioningState": { "type": "string" },
                "hardwareProfile": { "type": "object" },
                "storageProfile": { "type": "object" },
                "osProfile": { "type": "object" },
                "networkProfile": { "type": "object" },
                "instanceView": { "type": "object" }
            }
        }
    });

    let provider_ns_prop = json!({
        "type": "string",
        "description": "ARM resource provider namespace, e.g. 'Microsoft.CognitiveServices', 'Microsoft.Compute', or 'Microsoft.Storage'."
    });
    let resource_type_prop = json!({
        "type": "string",
        "description": "ARM resource type segment, e.g. 'accounts', 'virtualMachines', or 'storageAccounts'."
    });
    let resource_name_prop = json!({
        "type": "string",
        "description": "Name of the target Azure resource."
    });

    vec![
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "list_subscriptions",
            method: "GET",
            path_and_query: "/subscriptions?api-version=2022-12-01",
            is_write: false,
            summary: "List Azure subscriptions accessible to the signed-in account.",
            tags: &["azure", "arm", "subscriptions", "tenants", "list"],
            inputs: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
            outputs: arm_list_output(json!({
                "id": { "type": "string" },
                "subscriptionId": { "type": "string" },
                "tenantId": { "type": "string" },
                "displayName": { "type": "string" },
                "state": { "type": "string" }
            })),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "get_subscription",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}?api-version=2022-12-01",
            is_write: false,
            summary: "Get metadata and state for an Azure subscription.",
            tags: &["azure", "arm", "subscription"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop()
                },
                "required": ["subscriptionId"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "subscriptionId": { "type": "string" },
                    "tenantId": { "type": "string" },
                    "displayName": { "type": "string" },
                    "state": { "type": "string" },
                    "subscriptionPolicies": { "type": "object" }
                }
            }),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "list_locations",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/locations?api-version=2022-12-01",
            is_write: false,
            summary: "List Azure regions and locations available to a subscription.",
            tags: &["azure", "arm", "locations", "regions", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop()
                },
                "required": ["subscriptionId"]
            }),
            outputs: arm_list_output(json!({
                "id": { "type": "string" },
                "name": { "type": "string" },
                "displayName": { "type": "string" },
                "regionalDisplayName": { "type": "string" },
                "metadata": { "type": "object" }
            })),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "list_resource_groups",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourcegroups?api-version=2024-03-01",
            is_write: false,
            summary: "List resource groups in an Azure subscription.",
            tags: &["azure", "arm", "resource-groups", "rg", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "$filter": {
                        "type": "string",
                        "description": "Optional OData tag filter, e.g. \"tagName eq 'env' and tagValue eq 'prod'\"."
                    },
                    "$top": {
                        "type": "integer",
                        "description": "Optional maximum number of resource groups to return per page."
                    }
                },
                "required": ["subscriptionId"]
            }),
            outputs: arm_list_output(rg_item_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "get_resource_group",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}?api-version=2024-03-01",
            is_write: false,
            summary: "Get metadata and tags for an Azure resource group.",
            tags: &["azure", "arm", "resource-group", "rg", "tags"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop()
                },
                "required": ["subscriptionId", "resourceGroupName"]
            }),
            outputs: arm_resource_output(rg_item_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "create_or_update_resource_group",
            method: "PUT",
            path_and_query: "/subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}?api-version=2024-03-01",
            is_write: true,
            summary: "Create or update tags on an Azure resource group.",
            tags: &["azure", "arm", "resource-group", "rg", "create", "update", "tags"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "location": {
                        "type": "string",
                        "description": "Azure region for the resource group, e.g. 'eastus2' or 'westeurope'."
                    },
                    "tags": {
                        "type": "object",
                        "description": "Optional key/value string tags on the resource group.",
                        "additionalProperties": { "type": "string" }
                    }
                },
                "required": ["subscriptionId", "resourceGroupName", "location"]
            }),
            outputs: arm_resource_output(rg_item_props),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "list_resources",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resources?api-version=2024-03-01",
            is_write: false,
            summary: "List or filter Azure resources across a subscription.",
            tags: &["azure", "arm", "resources", "inventory", "filter", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "$filter": {
                        "type": "string",
                        "description": "Optional OData filter, e.g. \"resourceType eq 'Microsoft.CognitiveServices/accounts'\"."
                    },
                    "$top": {
                        "type": "integer",
                        "description": "Optional maximum number of resources to return per page."
                    }
                },
                "required": ["subscriptionId"]
            }),
            outputs: arm_list_output(generic_resource_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "list_rg_resources",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/resources?api-version=2024-03-01",
            is_write: false,
            summary: "List Azure resources inside a specific resource group.",
            tags: &["azure", "arm", "resources", "resource-group", "rg", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "$filter": {
                        "type": "string",
                        "description": "Optional OData filter expression."
                    },
                    "$top": {
                        "type": "integer",
                        "description": "Optional maximum number of resources to return per page."
                    }
                },
                "required": ["subscriptionId", "resourceGroupName"]
            }),
            outputs: arm_list_output(generic_resource_props),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "list_key_vaults",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/providers/Microsoft.KeyVault/vaults?api-version=2023-07-01",
            is_write: false,
            summary: "List Azure Key Vaults in a subscription (metadata and vaultUri only; never reads secret values).",
            tags: &["azure", "arm", "keyvault", "key-vault", "vaults", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop()
                },
                "required": ["subscriptionId"]
            }),
            outputs: arm_list_output(vault_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "get_key_vault",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}?api-version=2023-07-01",
            is_write: false,
            summary: "Get configuration, SKU, RBAC or access-policy metadata, and vaultUri of an Azure Key Vault.",
            tags: &["azure", "arm", "keyvault", "key-vault", "vault"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "vaultName": {
                        "type": "string",
                        "description": "Name of the Azure Key Vault."
                    }
                },
                "required": ["subscriptionId", "resourceGroupName", "vaultName"]
            }),
            outputs: arm_resource_output(vault_props),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "list_storage_accounts",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/providers/Microsoft.Storage/storageAccounts?api-version=2023-05-01",
            is_write: false,
            summary: "List Azure Storage accounts in a subscription (endpoints and SKU metadata only; never reads keys).",
            tags: &["azure", "arm", "storage", "storage-accounts", "blob", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop()
                },
                "required": ["subscriptionId"]
            }),
            outputs: arm_list_output(storage_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "get_storage_account",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}?api-version=2023-05-01",
            is_write: false,
            summary: "Get properties and endpoints of an Azure Storage account.",
            tags: &["azure", "arm", "storage", "storage-account", "blob", "endpoints"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "accountName": {
                        "type": "string",
                        "description": "Azure Storage account name."
                    }
                },
                "required": ["subscriptionId", "resourceGroupName", "accountName"]
            }),
            outputs: arm_resource_output(storage_props),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "list_virtual_machines",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/providers/Microsoft.Compute/virtualMachines?api-version=2024-07-01",
            is_write: false,
            summary: "List Azure virtual machines across a subscription.",
            tags: &["azure", "arm", "compute", "vm", "virtual-machines", "list"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop()
                },
                "required": ["subscriptionId"]
            }),
            outputs: arm_list_output(vm_props.clone()),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "get_virtual_machine",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachines/{vmName}?api-version=2024-07-01",
            is_write: false,
            summary: "Get hardware, OS, network, and power-state ($expand=\"instanceView\") details of an Azure VM.",
            tags: &["azure", "arm", "compute", "vm", "virtual-machine", "instance-view", "power-state"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "vmName": {
                        "type": "string",
                        "description": "Name of the Azure virtual machine."
                    },
                    "$expand": {
                        "type": "string",
                        "description": "Optional expansion, e.g. 'instanceView' to include runtime power state."
                    }
                },
                "required": ["subscriptionId", "resourceGroupName", "vmName"]
            }),
            outputs: arm_resource_output(vm_props),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "list_metric_definitions",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/{providerNamespace}/{resourceType}/{resourceName}/providers/Microsoft.Insights/metricDefinitions?api-version=2024-02-01",
            is_write: false,
            summary: "List available Azure Monitor metric names (e.g. token usage, latency, 429 throttles) for any Azure resource.",
            tags: &["azure", "monitor", "insights", "metrics", "definitions", "tokens", "latency"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "providerNamespace": provider_ns_prop.clone(),
                    "resourceType": resource_type_prop.clone(),
                    "resourceName": resource_name_prop.clone()
                },
                "required": ["subscriptionId", "resourceGroupName", "providerNamespace", "resourceType", "resourceName"]
            }),
            outputs: arm_list_output(json!({
                "id": { "type": "string" },
                "namespace": { "type": "string" },
                "unit": { "type": "string" },
                "primaryAggregationType": { "type": "string" },
                "name": {
                    "type": "object",
                    "properties": {
                        "value": { "type": "string" },
                        "localizedValue": { "type": "string" }
                    }
                },
                "dimensions": { "type": "array", "items": { "type": "object" } }
            })),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "query_resource_metrics",
            method: "GET",
            path_and_query: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/{providerNamespace}/{resourceType}/{resourceName}/providers/Microsoft.Insights/metrics?api-version=2024-02-01",
            is_write: false,
            summary: "Query Azure Monitor time-series metrics (tokens, requests, errors, latency, CPU) for an Azure resource.",
            tags: &["azure", "monitor", "insights", "metrics", "timeseries", "tokens", "usage", "latency", "cpu"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "resourceGroupName": rg_prop(),
                    "providerNamespace": provider_ns_prop,
                    "resourceType": resource_type_prop,
                    "resourceName": resource_name_prop,
                    "metricnames": {
                        "type": "string",
                        "description": "Optional comma-separated metric names, e.g. 'ProcessedPromptTokens,GeneratedCompletionTokens'."
                    },
                    "timespan": {
                        "type": "string",
                        "description": "Optional ISO-8601 time interval, e.g. '2026-12-01T00:00:00Z/2026-12-06T00:00:00Z' or 'PT24H'."
                    },
                    "interval": {
                        "type": "string",
                        "description": "Optional ISO-8601 aggregation grain, e.g. 'PT1H', 'PT5M', or 'P1D'."
                    },
                    "aggregation": {
                        "type": "string",
                        "description": "Optional comma-separated aggregations, e.g. 'Total,Average'."
                    },
                    "$filter": {
                        "type": "string",
                        "description": "Optional dimension filter, e.g. \"ModelDeploymentName eq 'gpt-4o'\"."
                    }
                },
                "required": ["subscriptionId", "resourceGroupName", "providerNamespace", "resourceType", "resourceName"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "timespan": { "type": "string" },
                    "interval": { "type": "string" },
                    "namespace": { "type": "string" },
                    "value": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string" },
                                "name": { "type": "object" },
                                "unit": { "type": "string" },
                                "timeseries": { "type": "array", "items": { "type": "object" } }
                            }
                        }
                    }
                }
            }),
            body_field: None,
        },
        ToolDef {
            manual: AZURE_CORE_MANUAL,
            name: "query_subscription_cost",
            method: "POST",
            path_and_query: "/subscriptions/{subscriptionId}/providers/Microsoft.CostManagement/query?api-version=2023-11-01",
            is_write: false,
            summary: "Query Azure Cost Management actual or amortized spend grouped by resource, service, or day.",
            tags: &["azure", "cost", "billing", "spend", "cost-management", "budget", "query"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "subscriptionId": sub_prop(),
                    "type": {
                        "type": "string",
                        "description": "Query type, e.g. 'ActualCost' or 'AmortizedCost'."
                    },
                    "timeframe": {
                        "type": "string",
                        "description": "Timeframe preset ('MonthToDate', 'BillingMonthToDate', 'TheLastMonth', 'WeekToDate') or 'Custom'."
                    },
                    "timePeriod": {
                        "type": "object",
                        "description": "Custom date range {\"from\": \"...\", \"to\": \"...\"} (ISO-8601), required when timeframe is 'Custom'.",
                        "properties": {
                            "from": { "type": "string", "format": "date-time" },
                            "to": { "type": "string", "format": "date-time" }
                        },
                        "required": ["from", "to"]
                    },
                    "dataset": {
                        "type": "object",
                        "description": "Aggregation, granularity ('Daily' or 'None'), and optional grouping/filter definition.",
                        "properties": {
                            "granularity": {
                                "type": "string",
                                "description": "'Daily', 'Monthly', or 'None'."
                            },
                            "aggregation": {
                                "type": "object",
                                "description": "Named aggregations, e.g. {\"totalCost\": {\"name\": \"Cost\", \"function\": \"Sum\"}}."
                            },
                            "grouping": {
                                "type": "array",
                                "description": "Optional grouping clauses, e.g. [{\"type\": \"Dimension\", \"name\": \"ServiceName\"}].",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "type": { "type": "string" },
                                        "name": { "type": "string" }
                                    },
                                    "required": ["type", "name"]
                                }
                            },
                            "filter": {
                                "type": "object",
                                "description": "Optional Cost Management dimension or tag filter expression."
                            }
                        }
                    }
                },
                "required": ["subscriptionId", "type", "timeframe", "dataset"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "properties": {
                        "type": "object",
                        "properties": {
                            "nextLink": { "type": "string" },
                            "columns": { "type": "array", "items": { "type": "object" } },
                            "rows": { "type": "array", "items": { "type": "array" } }
                        }
                    }
                }
            }),
            body_field: None,
        },
    ]
}

fn build_tool_json(def: &ToolDef, auth_header: &str) -> Value {
    let tested = TESTED_WRITES.contains(&(def.manual, def.name));
    let mut description = String::new();
    if def.is_write && !tested {
        description.push_str(UNTESTED);
        description.push(' ');
    }
    description.push_str(def.summary);
    if def.method == "DELETE" {
        description.push(' ');
        description.push_str(DELETE_NOTE);
    }

    let mut tags: Vec<Value> = def
        .tags
        .iter()
        .map(|t| Value::String((*t).to_string()))
        .collect();
    if def.is_write && !tested && !def.tags.contains(&"untested") {
        tags.push(json!("untested"));
    }

    let mut template = Map::new();
    template.insert("call_template_type".into(), json!("http"));
    template.insert("http_method".into(), json!(def.method));
    template.insert(
        "url".into(),
        json!(format!("{BASE_URL}{}", def.path_and_query)),
    );
    template.insert(
        "headers".into(),
        json!({
            "Authorization": auth_header
        }),
    );
    if let Some(bf) = def.body_field {
        template.insert("body_field".into(), json!(bf));
    }

    json!({
        "name": def.name,
        "description": description,
        "tags": tags,
        "inputs": def.inputs,
        "outputs": def.outputs,
        "tool_call_template": Value::Object(template)
    })
}

pub fn generate(read_only: bool) -> Generated {
    let auth_header = format!("Bearer ${{{AZURE_TOKEN_VAR}}}");
    let mut all_defs = build_core_tools();
    all_defs.extend(build_ai_tools());

    let mut manual_tools: IndexMap<&'static str, Vec<Value>> = IndexMap::new();
    for m in MANUALS {
        manual_tools.insert(m.name, Vec::new());
    }

    let mut report_tools = Vec::new();
    let mut omitted_writes = 0usize;

    for def in &all_defs {
        if read_only && def.is_write {
            omitted_writes += 1;
            continue;
        }
        let tool_json = build_tool_json(def, &auth_header);
        manual_tools
            .get_mut(def.manual)
            .expect("known manual")
            .push(tool_json);
        report_tools.push(json!({
            "manual": def.manual,
            "name": def.name,
            "method": def.method,
            "url": format!("{BASE_URL}{}", def.path_and_query),
            "read_only": !def.is_write,
            "tested_write": def.is_write && TESTED_WRITES.contains(&(def.manual, def.name))
        }));
    }

    let mut manuals = IndexMap::new();
    let mut manual_counts = Map::new();
    for m in MANUALS {
        let tools = manual_tools.swap_remove(m.name).unwrap_or_default();
        manual_counts.insert(m.name.to_string(), json!(tools.len()));
        manuals.insert(
            m.name,
            json!({
                "utcp_version": "1.0.0",
                "manual_version": env!("CARGO_PKG_VERSION"),
                "description": m.description,
                "tools": tools
            }),
        );
    }

    let report = json!({
        "generator_version": env!("CARGO_PKG_VERSION"),
        "base_url": BASE_URL,
        "token_var": AZURE_TOKEN_VAR,
        "required_scopes": [AZURE_SCOPE],
        "read_only": read_only,
        "omitted_writes_in_read_only": omitted_writes,
        "total_tools": report_tools.len(),
        "manual_tool_counts": Value::Object(manual_counts),
        "tools": report_tools,
        "excluded_by_design": [
            {
                "category": "secret_and_key_retrieval",
                "endpoints": [
                    "POST /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}/listKeys",
                    "POST /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}/listKeys",
                    "GET https://{vaultName}.vault.azure.net/secrets/{secretName}"
                ],
                "reason": "Static API keys, storage account keys, and Key Vault secret values are excluded so plaintext secrets never enter agent context or logs."
            },
            {
                "category": "destructive_resource_deletes",
                "endpoints": [
                    "DELETE /subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}",
                    "DELETE /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts/{accountName}",
                    "DELETE /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}",
                    "DELETE /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}",
                    "DELETE /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachines/{vmName}"
                ],
                "reason": "Destructive subscription, resource-group, AI-account, vault, storage, and VM deletions are omitted; only azure_ai.delete_deployment is included."
            },
            {
                "category": "rbac_role_assignments",
                "endpoints": [
                    "PUT /{scope}/providers/Microsoft.Authorization/roleAssignments/{roleAssignmentName}",
                    "DELETE /{scope}/providers/Microsoft.Authorization/roleAssignments/{roleAssignmentName}"
                ],
                "reason": "IAM and RBAC privilege mutations stay outside agent-callable manuals."
            }
        ]
    });

    let scopes_markdown = format!(
        "# Delegated Scopes (`azure-manuals`)\n\n\
         Target: **Azure Resource Manager** (`{BASE_URL}`)\n\n\
         Token placeholder: `${{{AZURE_TOKEN_VAR}}}`\n\n\
         Required OAuth 2.0 scope:\n\
         - `{AZURE_SCOPE}` (Entra ID `user_impersonation` on Azure Service Management)\n\n\
         Notes:\n\
         - Azure RBAC on target subscriptions and resource groups governs what the signed-in principal can read or\n\
           modify (`Reader` and `Cost Management Reader` for read-only calls; `Cognitive Services Contributor` or\n\
           `Contributor` for account and deployment mutations).\n\
         - Key Vault data-plane scopes (`https://vault.azure.net/.default`) and `listKeys` endpoints are intentionally\n\
           not used.\n"
    );

    Generated {
        manuals,
        report,
        scopes_markdown,
    }
}
