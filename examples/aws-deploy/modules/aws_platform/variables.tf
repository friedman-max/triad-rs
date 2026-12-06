# Keep this file in sync with ../../terraform/variables.tf.
variable "name" {
  description = "Prefix for every resource name."
  type        = string
  default     = "triad-bank"
}

variable "aws_region" {
  description = "AWS region to deploy into."
  type        = string
  default     = "us-east-1"
}

variable "alb_ingress_cidrs" {
  description = "CIDRs allowed to reach the load balancer. Required, with no default: the app has no authentication, so decide who can reach it (e.g. your office /32). Use [\"0.0.0.0/0\"] only after adding auth."
  type        = list(string)

  validation {
    condition     = length(var.alb_ingress_cidrs) > 0
    error_message = "alb_ingress_cidrs must list at least one CIDR."
  }
}

variable "image_tag" {
  description = "Tag of the bank-server image in the ECR repository this stack creates (push it first; see README)."
  type        = string
}

variable "certificate_arn" {
  description = "ACM certificate ARN for HTTPS on the ALB. Empty = plain HTTP on port 80 (demo only)."
  type        = string
  default     = ""
}

variable "vpc_cidr" {
  description = "VPC CIDR block (two public and two private /20 subnets are carved from it)."
  type        = string
  default     = "10.40.0.0/16"
}

variable "desired_count" {
  description = "Number of Fargate tasks."
  type        = number
  default     = 1
}

variable "task_cpu" {
  description = "Fargate task CPU units."
  type        = number
  default     = 256
}

variable "task_memory" {
  description = "Fargate task memory (MiB)."
  type        = number
  default     = 512
}

variable "db_instance_class" {
  description = "RDS instance class."
  type        = string
  default     = "db.t4g.micro"
}

variable "db_engine_version" {
  description = "RDS PostgreSQL major version."
  type        = string
  default     = "17"
}

variable "db_allocated_storage" {
  description = "RDS storage in GiB."
  type        = number
  default     = 20
}

variable "db_multi_az" {
  description = "Run RDS Multi-AZ (roughly doubles the DB cost)."
  type        = bool
  default     = false
}

variable "db_deletion_protection" {
  description = "Protect the database from `terraform destroy`. Set false (and apply) before tearing down."
  type        = bool
  default     = true
}

variable "db_skip_final_snapshot" {
  description = "Skip the final snapshot on destroy (data is lost). Keep false outside throwaway demos."
  type        = bool
  default     = false
}

variable "log_retention_days" {
  description = "CloudWatch Logs retention."
  type        = number
  default     = 30
}

variable "rust_log" {
  description = "RUST_LOG for the service."
  type        = string
  default     = "info"
}

variable "allow_destroy_with_data" {
  description = "When true, S3 force_destroy and ECR force_delete are on, so terraform destroy can remove a versioned bucket and a non-empty registry. Keep false outside throwaway demos."
  type        = bool
  default     = false
}

variable "alb_idle_timeout" {
  description = "ALB idle timeout in seconds. Live SSE keep-alives are every 15s. 120 leaves room for one miss. The maximum is 4000."
  type        = number
  default     = 120

  validation {
    condition     = var.alb_idle_timeout >= 1 && var.alb_idle_timeout <= 4000
    error_message = "alb_idle_timeout must be between 1 and 4000 seconds."
  }
}

variable "alarm_actions" {
  description = "SNS topic ARNs notified by the CloudWatch alarms. Empty means the alarms exist and nobody is emailed."
  type        = list(string)
  default     = []
}
