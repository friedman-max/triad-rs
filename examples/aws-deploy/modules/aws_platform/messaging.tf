module "messaging" {
  source = "../messaging"

  queue_name              = "${var.name}-events"
  dlq_name                = "${var.name}-events-dlq"
  bucket_prefix           = "${var.name}-exports-"
  allow_destroy_with_data = var.allow_destroy_with_data
}
