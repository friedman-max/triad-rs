variable "aws_region" {
  description = "Region for the state bucket and the OIDC provider."
  type        = string
  default     = "us-east-1"
}

variable "state_bucket_name" {
  description = "Globally unique name for the private Terraform state bucket. Not committed with a real value."
  type        = string

  validation {
    condition     = can(regex("^[a-z0-9][a-z0-9.-]{1,61}[a-z0-9]$", var.state_bucket_name))
    error_message = "state_bucket_name must be a DNS-style S3 bucket name."
  }
}

variable "github_repo" {
  description = "GitHub repository allowed to assume the roles, as owner/name."
  type        = string
  default     = "justhamade/triad-rs"
}
