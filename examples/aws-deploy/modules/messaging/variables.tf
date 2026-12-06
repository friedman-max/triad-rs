variable "queue_name" {
  description = "SQS queue the outbox relay publishes to."
  type        = string
}

variable "dlq_name" {
  description = "Dead-letter queue for the events queue."
  type        = string
}

variable "bucket_name" {
  description = "Exact S3 bucket name. Set this or bucket_prefix, not both. Local MiniStack uses a fixed name so the app URL stays stable."
  type        = string
  default     = null
}

variable "bucket_prefix" {
  description = "S3 bucket prefix (AWS appends a unique suffix). Set this or bucket_name, not both."
  type        = string
  default     = null
}

variable "allow_destroy_with_data" {
  description = "When true, S3 force_destroy is on so destroy can remove a versioned bucket."
  type        = bool
  default     = false
}

variable "enforce_tls" {
  description = "Deny non-TLS access to the bucket. Turn off for MiniStack, which is plain HTTP."
  type        = bool
  default     = true
}

variable "sqs_managed_sse" {
  description = "Turn on SQS-managed encryption."
  type        = bool
  default     = true
}

variable "bucket_sse" {
  description = "Turn on SSE-S3."
  type        = bool
  default     = true
}

variable "versioning" {
  description = "Enable bucket versioning."
  type        = bool
  default     = true
}

variable "block_public_access" {
  description = "Apply the S3 public access block."
  type        = bool
  default     = true
}

variable "ownership_controls" {
  description = "Set object ownership to BucketOwnerEnforced."
  type        = bool
  default     = true
}

variable "enable_redrive" {
  description = "Attach the dead-letter redrive policy (maxReceiveCount 5)."
  type        = bool
  default     = true
}
