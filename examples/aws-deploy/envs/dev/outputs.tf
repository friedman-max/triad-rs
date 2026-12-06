output "url" {
  description = "Service URL (HTTP unless certificate_arn is set; point your DNS at alb_dns_name for HTTPS)."
  value       = module.platform.url
}

output "alb_dns_name" {
  description = "Load balancer DNS name."
  value       = module.platform.alb_dns_name
}

output "ecr_repository_url" {
  description = "Push the bank-server image here."
  value       = module.platform.ecr_repository_url
}

output "events_queue_url" {
  description = "SQS queue the outbox relay publishes to."
  value       = module.platform.events_queue_url
}

output "exports_bucket" {
  description = "S3 bucket for POST /accounts/{id}/export."
  value       = module.platform.exports_bucket
}

output "db_endpoint" {
  description = "RDS endpoint (private; reachable only from the tasks' security group)."
  value       = module.platform.db_endpoint
}

output "db_secret_arn" {
  description = "Secrets Manager secret holding the RDS master credentials (managed and rotated by RDS)."
  value       = module.platform.db_secret_arn
}

output "log_group" {
  description = "CloudWatch Logs group with the service's JSON logs."
  value       = module.platform.log_group
}

output "cluster_name" {
  description = "ECS cluster name (for aws ecs update-service after a password rotation)."
  value       = module.platform.cluster_name
}

output "service_name" {
  description = "ECS service name."
  value       = module.platform.service_name
}

output "image_uri" {
  description = "ECR image URI the service is configured to run (`repository_url:image_tag`)."
  value       = module.platform.image_uri
}

output "private_subnet_ids" {
  description = "Private subnet ids, for a one-off `aws ecs run-task` of the migrate task."
  value       = module.platform.private_subnet_ids
}

output "app_security_group_id" {
  description = "Task security group, for a one-off migrate task."
  value       = module.platform.app_security_group_id
}

output "migrate_task_definition" {
  description = "Task definition ARN for `bank-server migrate`."
  value       = module.platform.migrate_task_definition
}
