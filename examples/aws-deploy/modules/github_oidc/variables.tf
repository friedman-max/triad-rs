variable "github_repo" {
  description = "GitHub repository allowed to assume the plan role, as owner/name."
  type        = string
  default     = "justhamade/triad-rs"

  validation {
    condition     = can(regex("^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$", var.github_repo))
    error_message = "github_repo must look like owner/name."
  }
}

variable "role_name_prefix" {
  description = "Prefix of the plan role, and of the export buckets whose configuration the plan may read."
  type        = string
  default     = "triad-bank"
}

variable "plan_environment" {
  description = "GitHub environment name whose OIDC subject may assume the plan role."
  type        = string
  default     = "aws-plan"
}

variable "plan_workflow" {
  description = "Workflow file name. The trust policy allows only this file on refs/heads/main."
  type        = string
  default     = "aws-plan.yml"
}

variable "state_bucket_name" {
  description = "Terraform state bucket. The plan role reads dev/ and prod/ state keys and writes only the .tflock objects."
  type        = string
}

variable "state_key_prefixes" {
  description = "State key prefixes. Each becomes <prefix>/terraform.tfstate, with a lock at <prefix>/terraform.tfstate.tflock."
  type        = list(string)
  default     = ["dev", "prod"]
}

variable "create_oidc_provider" {
  description = "Create the GitHub OIDC provider. Set false when the account already has one for token.actions.githubusercontent.com, and set existing_oidc_provider_arn."
  type        = bool
  default     = true
}

variable "existing_oidc_provider_arn" {
  description = "ARN of an existing GitHub OIDC provider. Required when create_oidc_provider is false."
  type        = string
  default     = null
}
