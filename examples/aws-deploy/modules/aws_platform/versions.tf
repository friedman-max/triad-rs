# AWS platform (VPC, RDS, ALB, ECS, IAM) plus the shared messaging module.
# Apply it from a root module that configures the AWS provider. Do not apply this directory.
terraform {
  required_version = ">= 1.6" # also works with OpenTofu >= 1.6

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
  }
}
