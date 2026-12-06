output "events_queue_url" {
  description = "SQS queue the outbox relay publishes to."
  value       = module.messaging.queue_url
}

output "events_queue_name" {
  description = "Events queue name."
  value       = module.messaging.queue_name
}

output "exports_bucket" {
  description = "S3 bucket for POST /accounts/{id}/export."
  value       = module.messaging.bucket_name
}

output "ministack_endpoint" {
  description = "Emulator URL this root was applied against."
  value       = var.ministack_endpoint
}
