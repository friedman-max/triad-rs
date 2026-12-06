variable "ministack_endpoint" {
  description = "MiniStack base URL. Must be http on a local host. Real AWS is rejected."
  type        = string
  default     = "http://localhost:4566"

  validation {
    condition     = can(regex("^http://(localhost|127\\.0\\.0\\.1|ministack|host\\.docker\\.internal):[0-9]+$", var.ministack_endpoint))
    error_message = "ministack_endpoint must be http://localhost, 127.0.0.1, ministack, or host.docker.internal with a port. This root does not talk to AWS."
  }
}

variable "aws_region" {
  description = "Region passed to the provider. MiniStack accepts us-east-1."
  type        = string
  default     = "us-east-1"
}

variable "queue_name" {
  description = "Events queue name. Matches TRIAD_EVENTS_QUEUE_NAME."
  type        = string
  default     = "triad-events"
}

variable "bucket_name" {
  description = "Export bucket name. Matches TRIAD_EXPORT_BUCKET."
  type        = string
  default     = "triad-exports"
}
