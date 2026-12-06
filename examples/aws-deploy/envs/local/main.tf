# App-facing resources only. VPC, NAT, flow logs, RDS, ALB, ECS and Secrets Manager are
# not applied here. bank-server uses a real Postgres (Compose or DATABASE_URL) and does
# not read Secrets Manager locally: the password is in DATABASE_URL.
#
# Queue encryption, the DLQ redrive policy, bucket versioning, SSE-S3, the public access
# block and ownership controls all apply on MiniStack 1.5.46. The TLS-only bucket policy
# stays off: the emulator is plain HTTP, and that policy would deny the export.
check "local_endpoint" {
  assert {
    condition     = !strcontains(var.ministack_endpoint, "amazonaws.com")
    error_message = "Refusing to plan the local stack against AWS."
  }
}

module "messaging" {
  source = "../../modules/messaging"

  queue_name              = var.queue_name
  dlq_name                = "${var.queue_name}-dlq"
  bucket_name             = var.bucket_name
  allow_destroy_with_data = true
  enforce_tls             = false
}
