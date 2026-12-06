output "url" {
  description = "Service URL (HTTP unless certificate_arn is set; point your DNS at alb_dns_name for HTTPS)."
  value       = "${var.certificate_arn == "" ? "http" : "https"}://${aws_lb.this.dns_name}"
}

output "alb_dns_name" {
  description = "Load balancer DNS name."
  value       = aws_lb.this.dns_name
}

output "ecr_repository_url" {
  description = "Push the bank-server image here."
  value       = aws_ecr_repository.app.repository_url
}

output "events_queue_url" {
  description = "SQS queue the outbox relay publishes to."
  value       = module.messaging.queue_url
}

output "exports_bucket" {
  description = "S3 bucket for POST /accounts/{id}/export."
  value       = module.messaging.bucket_name
}

output "db_endpoint" {
  description = "RDS endpoint (private; reachable only from the tasks' security group)."
  value       = aws_db_instance.this.address
}

output "db_secret_arn" {
  description = "Secrets Manager secret holding the RDS master credentials (managed and rotated by RDS)."
  value       = aws_db_instance.this.master_user_secret[0].secret_arn
}

output "log_group" {
  description = "CloudWatch Logs group with the service's JSON logs."
  value       = aws_cloudwatch_log_group.app.name
}

output "cluster_name" {
  description = "ECS cluster name (for aws ecs update-service after a password rotation)."
  value       = aws_ecs_cluster.this.name
}

output "service_name" {
  description = "ECS service name."
  value       = aws_ecs_service.app.name
}

output "image_uri" {
  description = "ECR image URI the service is configured to run (`repository_url:image_tag`)."
  value       = "${aws_ecr_repository.app.repository_url}:${var.image_tag}"
}

output "private_subnet_ids" {
  description = "Private subnet ids, for a one-off `aws ecs run-task` of the migrate task."
  value       = aws_subnet.private[*].id
}

output "app_security_group_id" {
  description = "Task security group, for a one-off migrate task."
  value       = aws_security_group.app.id
}

output "migrate_task_definition" {
  description = "Task definition ARN for `bank-server migrate`."
  value       = aws_ecs_task_definition.migrate.arn
}
