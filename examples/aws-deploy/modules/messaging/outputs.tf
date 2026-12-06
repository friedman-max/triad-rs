output "queue_url" {
  description = "SQS queue the outbox relay publishes to."
  value       = aws_sqs_queue.events.url
}

output "queue_arn" {
  description = "ARN of the events queue."
  value       = aws_sqs_queue.events.arn
}

output "queue_name" {
  description = "Name of the events queue."
  value       = aws_sqs_queue.events.name
}

output "dlq_name" {
  description = "Name of the dead-letter queue."
  value       = aws_sqs_queue.events_dlq.name
}

output "dlq_url" {
  description = "Dead-letter queue URL."
  value       = aws_sqs_queue.events_dlq.url
}

output "dlq_arn" {
  description = "ARN of the dead-letter queue."
  value       = aws_sqs_queue.events_dlq.arn
}

output "bucket_name" {
  description = "S3 bucket for POST /accounts/{id}/export."
  value       = aws_s3_bucket.exports.bucket
}

output "bucket_arn" {
  description = "ARN of the export bucket."
  value       = aws_s3_bucket.exports.arn
}
